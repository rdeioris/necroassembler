// What the playground's windows hear about: an assembly, the debugger's refresh, a stop... on()
// takes an AbortSignal, so a window's listeners go when it closes. A listener that throws is
// reported and the others still run.

export function createBus() {
  const subs = new Map();
  return {
    on(event, fn, signal) {
      if (signal?.aborted) return;
      if (!subs.has(event)) subs.set(event, new Set());
      subs.get(event).add(fn);
      signal?.addEventListener("abort", () => subs.get(event)?.delete(fn), { once: true });
    },
    emit(event, ...args) {
      for (const fn of [...(subs.get(event) ?? [])]) {
        try { fn(...args); } catch (e) { console.error(e); }
      }
    },
  };
}
