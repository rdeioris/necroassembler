// A tiny, safe expression language for the table generator: numbers, variables, + - * / % ^ (**),
// comparisons, && || !, the ternary ?:, parentheses and a fixed set of math functions. It is parsed
// into closures; nothing is ever passed to eval or Function, so a table formula cannot run code.

const FUNCS = {
  sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos, atan: Math.atan,
  atan2: Math.atan2, sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh,
  sqrt: Math.sqrt, cbrt: Math.cbrt, abs: Math.abs, sign: Math.sign,
  floor: Math.floor, ceil: Math.ceil, round: Math.round, trunc: Math.trunc,
  exp: Math.exp, log: Math.log, ln: Math.log, log2: Math.log2, log10: Math.log10, pow: Math.pow,
  min: Math.min, max: Math.max, hypot: Math.hypot,
  clamp: (x, lo, hi) => Math.min(hi, Math.max(lo, x)),
  frac: (x) => x - Math.floor(x),
  mod: (a, b) => a - b * Math.floor(a / b),          // always positive for b > 0
  lerp: (a, b, t) => a + (b - a) * t,
  deg: (r) => r * 180 / Math.PI, rad: (d) => d * Math.PI / 180,
  int: Math.trunc,
};
const CONSTS = { pi: Math.PI, tau: 2 * Math.PI, e: Math.E };

export const EXPR_FUNCTIONS = Object.keys(FUNCS);

function tokenize(src) {
  const out = [];
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (/\s/.test(c)) { i++; continue; }
    let m;
    const rest = src.slice(i);
    // ($ and 0x hex, 0b binary; % is always the remainder operator)
    if ((m = /^(0x[0-9a-f]+|\$[0-9a-f]+|0b[01]+|(\d+\.?\d*|\.\d+)(e[+-]?\d+)?)/i.exec(rest))) {
      const t = m[0];
      let v;
      if (/^0x/i.test(t)) v = parseInt(t.slice(2), 16);
      else if (t[0] === "$") v = parseInt(t.slice(1), 16);
      else if (/^0b/i.test(t)) v = parseInt(t.slice(2), 2);
      else v = parseFloat(t);
      out.push({ t: "num", v, at: i });
      i += t.length;
      continue;
    }
    if ((m = /^[A-Za-z_][A-Za-z0-9_]*/.exec(rest))) { out.push({ t: "id", v: m[0], at: i }); i += m[0].length; continue; }
    if ((m = /^(\*\*|<=|>=|==|!=|&&|\|\||<<|>>|[-+*/%^()<>!?:,&|~])/.exec(rest))) { out.push({ t: "op", v: m[0], at: i }); i += m[0].length; continue; }
    throw new Error(`unexpected '${c}' at ${i + 1}`);
  }
  out.push({ t: "end", at: src.length });
  return out;
}

/**
 * Compiles an expression into fn(vars) -> number. Throws Error with a readable message.
 * Variables are looked up in the object passed to fn; unknown names are reported at compile time
 * if `known` (a list of names) is given.
 */
export function compile(src, known = null) {
  const toks = tokenize(String(src));
  let p = 0;
  const peek = () => toks[p];
  const isOp = (v) => toks[p].t === "op" && toks[p].v === v;
  const take = (v) => { if (!isOp(v)) throw new Error(`expected '${v}' at ${toks[p].at + 1}`); p++; };

  function primary() {
    const t = peek();
    if (t.t === "num") { p++; const v = t.v; return () => v; }
    if (t.t === "id") {
      p++;
      const name = t.v;
      if (isOp("(")) {
        const f = Object.hasOwn(FUNCS, name.toLowerCase()) ? FUNCS[name.toLowerCase()] : null;
        if (!f) throw new Error(`unknown function '${name}'`);
        p++;
        const args = [];
        if (!isOp(")")) { do { args.push(ternary()); } while (isOp(",") && ++p); }
        take(")");
        return (vars) => f(...args.map((a) => a(vars)));
      }
      const isConst = Object.hasOwn(CONSTS, name.toLowerCase());
      if (known && !known.includes(name) && !isConst) throw new Error(`unknown name '${name}'`);
      const c = isConst ? CONSTS[name.toLowerCase()] : NaN;
      return (vars) => (vars && Object.hasOwn(vars, name) && typeof vars[name] === "number" ? vars[name] : c);
    }
    if (isOp("(")) { p++; const e = ternary(); take(")"); return e; }
    throw new Error(t.t === "end" ? "unexpected end of the expression" : `unexpected '${t.v}' at ${t.at + 1}`);
  }
  function power() {
    const base = primary();
    if (isOp("^") || isOp("**")) { p++; const ex = unary(); return (v) => Math.pow(base(v), ex(v)); }
    return base;
  }
  function unary() {
    if (isOp("-")) { p++; const e = unary(); return (v) => -e(v); }
    if (isOp("+")) { p++; return unary(); }
    if (isOp("!")) { p++; const e = unary(); return (v) => (e(v) ? 0 : 1); }
    if (isOp("~")) { p++; const e = unary(); return (v) => ~e(v); }
    return power();
  }
  const binary = (next, ops) => () => {
    let l = next();
    while (toks[p].t === "op" && ops[toks[p].v]) {
      const f = ops[toks[p].v]; p++;
      const a = l, b = next();
      l = (v) => f(a(v), b(v));
    }
    return l;
  };
  const mul = binary(unary, { "*": (a, b) => a * b, "/": (a, b) => a / b, "%": (a, b) => a % b });
  const add = binary(mul, { "+": (a, b) => a + b, "-": (a, b) => a - b });
  const shift = binary(add, { "<<": (a, b) => a * Math.pow(2, b), ">>": (a, b) => Math.floor(a / Math.pow(2, b)) });
  const cmp = binary(shift, { "<": (a, b) => +(a < b), ">": (a, b) => +(a > b), "<=": (a, b) => +(a <= b), ">=": (a, b) => +(a >= b) });
  const eq = binary(cmp, { "==": (a, b) => +(a === b), "!=": (a, b) => +(a !== b) });
  const band = binary(eq, { "&": (a, b) => a & b });
  const bor = binary(band, { "|": (a, b) => a | b });
  const and = binary(bor, { "&&": (a, b) => +(!!a && !!b) });
  const or = binary(and, { "||": (a, b) => +(!!a || !!b) });
  function ternary() {
    const c = or();
    if (isOp("?")) { p++; const a = ternary(); take(":"); const b = ternary(); return (v) => (c(v) ? a(v) : b(v)); }
    return c;
  }
  const fn = ternary();
  if (peek().t !== "end") throw new Error(`unexpected '${peek().v}' at ${peek().at + 1}`);
  return fn;
}

/** Evaluates once: evaluate("2*x+1", { x: 3 }) -> 7. */
export function evaluate(src, vars = {}) { return compile(src)(vars); }
