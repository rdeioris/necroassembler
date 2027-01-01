//! The rules between functions: handlers, `main`, and what can run at the same time.

use super::*;
use std::collections::VecDeque;

impl Checker<'_> {
    /// Finds the vector of a handler, which nothing else may have.
    pub(super) fn handler(&mut self, i: usize, h: &ast::Interrupt) {
        if self.target.vectors.is_empty() {
            let message = format!("nothing raises an interrupt on {}, so it has no handlers", self.target.name);
            return self.error(h.name.span, message);
        }
        match self.fixed_address(&Some(h.at.clone())) {
            Err(e) => self.report(e),
            Ok(address) => {
                let address = address.unwrap_or_default();
                let Some(vector) = self.target.vector(address) else {
                    let list: Vec<String> = self.target.vectors.iter().map(|v| format!("${:X}", v.address)).collect();
                    let message = format!(
                        "${address:X} is not an interrupt vector on {}: they are {}",
                        self.target.name,
                        list.join(", ")
                    );
                    return self.error(h.at.span, message);
                };
                if let Some(other) = self.funcs.iter().find(|f| f.vector.is_some_and(|v| v.address == address)) {
                    let message = format!("'{}' already handles ${address:X}", other.name);
                    return self.error(h.at.span, message);
                }
                self.funcs[i].vector = Some(vector);
            }
        }
    }

    /// The checks that need every function, giving the number of `main`.
    pub(super) fn finish(&mut self) -> Option<usize> {
        let main = self.main();
        let mut start: Vec<usize> = (0..self.callables.len()).filter(|i| self.is_handler(*i)).collect();
        start.extend(main);
        start.extend(&self.roots);
        for i in start {
            for f in self.reach(i).into_keys() {
                self.funcs[f].used = true;
            }
        }
        if self.target.cpu.fixed_locals() {
            self.recursion();
            self.shared(main);
        }
        main
    }

    fn is_handler(&self, i: usize) -> bool {
        matches!(self.callables[i], Callable::Interrupt(_))
    }

    fn main(&mut self) -> Option<usize> {
        let Some((Global::Func(i), span)) = self.names.get("main").copied() else {
            self.error(Span { file: 0, line: 1, col: 1, len: 1 }, "the program has no 'fn main()'");
            return None;
        };
        let Callable::Fn(f) = self.callables[i] else {
            self.error(span, "'main' is a function, not an interrupt handler");
            return None;
        };
        if !f.params.is_empty() || f.ret.is_some() {
            self.error(span, "'main' takes nothing and returns nothing");
        }
        let ends = match f.body.stmts.last().map(|s| &s.kind) {
            Some(ast::StmtKind::While(cond, body)) => matches!(cond.kind, ast::ExprKind::Bool(true)) && !breaks(body),
            _ => false,
        };
        if !ends {
            let message = "'main' has nowhere to return to: end it with 'while true { ... }', without 'break'";
            self.error(f.body.end, message);
        }
        Some(i)
    }

    /// What `from` can run, itself included, each with the function that calls it first.
    fn reach(&self, from: usize) -> HashMap<usize, usize> {
        let mut found = HashMap::from([(from, from)]);
        let mut todo = VecDeque::from([from]);
        while let Some(f) = todo.pop_front() {
            for &called in &self.funcs[f].calls {
                // naming a handler takes its address
                if !self.is_handler(called) && !found.contains_key(&called) {
                    found.insert(called, f);
                    todo.push_back(called);
                }
            }
        }
        found
    }

    /// Where locals have fixed addresses, no function can start while it is running.
    fn recursion(&mut self) {
        let mut seen: Vec<usize> = Vec::new();
        for i in 0..self.funcs.len() {
            let calls = self.funcs[i].calls.clone();
            let Some(&through) = calls.iter().find(|c| !self.is_handler(**c) && self.reach(**c).contains_key(&i))
            else {
                continue;
            };
            // one report for each circle
            if seen.iter().any(|s| self.reach(*s).contains_key(&i) && self.reach(i).contains_key(s)) {
                continue;
            }
            seen.push(i);
            let name = &self.funcs[i].name;
            let through = if through == i { String::new() } else { format!(" through '{}'", self.funcs[through].name) };
            let cpu = self.target.cpu.name();
            let message =
                format!("'{name}' calls itself{through}: on the {cpu} the variables of a function have fixed places");
            self.error(self.funcs[i].span, message);
        }
    }

    fn shared(&mut self, main: Option<usize>) {
        let mut runs: Vec<(usize, u8)> = main.map(|m| (m, 0)).into_iter().collect();
        runs.extend((0..self.funcs.len()).filter_map(|i| self.funcs[i].vector.map(|v| (i, v.level))));
        let mut told: Vec<usize> = Vec::new();
        for (n, &(a, low)) in runs.iter().enumerate() {
            for &(b, high) in &runs[n + 1..] {
                if low == high {
                    continue;
                }
                let (first, second) = (self.reach(a), self.reach(b));
                let mut both: Vec<usize> = first.keys().filter(|f| second.contains_key(f)).copied().collect();
                both.sort();
                for f in both {
                    if told.contains(&f) {
                        continue;
                    }
                    told.push(f);
                    let name = |i: usize| &self.funcs[i].name;
                    let way = |root: usize, caller: usize| {
                        if root == caller {
                            format!("'{}'", name(root))
                        } else {
                            format!("'{}' in '{}'", name(caller), name(root))
                        }
                    };
                    let message = format!(
                        "'{}' is called by {} and by {}, and one can interrupt the other: on the {} the variables of a function have fixed places",
                        name(f),
                        way(a, first[&f]),
                        way(b, second[&f]),
                        self.target.cpu.name()
                    );
                    self.error(self.funcs[f].span, message);
                }
            }
        }
    }
}

/// True if a loop's body has a `break` out of that loop.
fn breaks(block: &ast::Block) -> bool {
    block.stmts.iter().any(|s| match &s.kind {
        ast::StmtKind::Break => true,
        ast::StmtKind::If(_, yes, no) => breaks(yes) || no.as_ref().is_some_and(breaks),
        ast::StmtKind::Block(b) => breaks(b),
        _ => false,
    })
}
