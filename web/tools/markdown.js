// A small Markdown renderer for the hardware reference (docs/reference): headings with
// GitHub-style ids, paragraphs, lists, tables, code blocks and inline code, emphasis and links.
// Nothing here touches the DOM, so it can be tested under node.

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** The id GitHub gives a heading: lower case, punctuation dropped, spaces to dashes. */
export function headingId(text) {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
}

/** Renders inline Markdown (code, bold, italic, links, <br>) to HTML. */
export function inline(s) {
  const parts = s.split(/(`[^`]*`)/);
  return parts.map((p, i) => {
    if (i % 2) return "<code>" + esc(p.slice(1, -1)) + "</code>";
    let h = esc(p).replace(/&lt;br&gt;/g, "<br>");
    h = h.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, u) => {
      const ext = /^https?:/.test(u);
      return `<a href="${u}"${ext ? ' target="_blank" rel="noopener"' : ""}>${t}</a>`;
    });
    h = h.replace(/(^|[\s(])(https?:\/\/[^\s<)]+[^\s<).,;:])/g, '$1<a href="$2" target="_blank" rel="noopener">$2</a>');
    h = h.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    h = h.replace(/(^|[^*\w])\*([^*\s][^*]*?)\*(?![*\w])/g, "$1<em>$2</em>");
    return h;
  }).join("");
}

function splitRow(line) {
  const cells = [];
  let cur = "", tick = false;
  const body = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === "\\" && body[i + 1] === "|") { cur += "|"; i++; continue; }
    if (c === "`") tick = !tick;
    if (c === "|" && !tick) { cells.push(cur.trim()); cur = ""; continue; }
    cur += c;
  }
  cells.push(cur.trim());
  return cells;
}

/** Renders a Markdown document to HTML. */
export function render(md) {
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const out = [];
  let para = [];
  const flush = () => { if (para.length) { out.push("<p>" + inline(para.join(" ")) + "</p>"); para = []; } };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    let m;
    if (!line.trim()) { flush(); continue; }
    if (line.startsWith("```")) {
      flush();
      const code = [];
      while (++i < lines.length && !lines[i].startsWith("```")) code.push(lines[i]);
      out.push("<pre><code>" + esc(code.join("\n")) + "</code></pre>");
      continue;
    }
    if ((m = /^(#{1,6})\s+(.*)$/.exec(line))) {
      flush();
      const n = m[1].length;
      out.push(`<h${n} id="${headingId(m[2])}">${inline(m[2])}</h${n}>`);
      continue;
    }
    if (line.startsWith("|") && /^\|?\s*:?-{3,}/.test(lines[i + 1] || "")) {
      flush();
      const head = splitRow(line);
      i++;
      const rows = [];
      while (i + 1 < lines.length && lines[i + 1].startsWith("|")) rows.push(splitRow(lines[++i]));
      out.push("<table><thead><tr>" + head.map((c) => "<th>" + inline(c) + "</th>").join("") + "</tr></thead><tbody>" +
        rows.map((r) => "<tr>" + r.map((c) => "<td>" + inline(c) + "</td>").join("") + "</tr>").join("") + "</tbody></table>");
      continue;
    }
    if ((m = /^(\s*)([-*]|\d+\.)\s+(.*)$/.exec(line))) {
      flush();
      const ordered = /\d/.test(m[2]);
      const items = [m[3]];
      while (i + 1 < lines.length) {
        const next = lines[i + 1];
        const n = /^\s*([-*]|\d+\.)\s+(.*)$/.exec(next);
        if (n) { items.push(n[2]); i++; }
        else if (next.trim() && /^\s{2,}/.test(next)) { items[items.length - 1] += " " + next.trim(); i++; }
        else break;
      }
      const tag = ordered ? "ol" : "ul";
      out.push(`<${tag}>` + items.map((t) => "<li>" + inline(t) + "</li>").join("") + `</${tag}>`);
      continue;
    }
    para.push(line.trim());
  }
  flush();
  return out.join("\n");
}
