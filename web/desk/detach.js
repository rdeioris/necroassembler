// Detaching a window into its own browser window: a popup of the same page context, with the
// page's styles and base URL copied in and the window's body moved there. The panel in the body
// keeps running: nothing is rebuilt, and it reaches the machine as before. The popup's keys go to
// the page's shortcuts, and when the popup goes away the desktop takes the body back.

/** Moves `body` into a new browser window. `opener`: the page's window; `title`; `rect`: the size
 * to open at; `keys`: { down(e), up(e), blur() } for the popup's keys (blur: the popup lost the
 * focus, so keys held in it will never come up there); `onClosed()`: the popup is going away (its
 * body can still be taken back). Returns the popup, or null when the browser blocked it. */
export function detachBody({ opener, body, title, rect, keys, onClosed }) {
  const w = Math.max(200, Math.round(rect.w)), h = Math.max(100, Math.round(rect.h));
  const popup = opener.open("", "", `popup,width=${w},height=${h}`);
  if (!popup) return null;
  const src = opener.document, doc = popup.document;
  doc.title = title;
  const base = doc.createElement("base");
  base.href = src.baseURI;
  doc.head.append(base);
  for (const el of src.head.querySelectorAll("style, link[rel=stylesheet]")) doc.head.append(doc.importNode(el, true));
  doc.body.className = "detached";
  doc.body.append(doc.adoptNode(body));
  doc.addEventListener("keydown", keys.down);
  doc.addEventListener("keyup", keys.up);
  if (keys.blur) popup.addEventListener("blur", keys.blur);
  let gone = false;
  popup.addEventListener("pagehide", () => {
    if (gone) return;
    gone = true;
    onClosed();
  });
  return popup;
}
