// Every kind of window the playground can open, by kind (see web/desk/desktop.js).

import editor from "./editor.js";
import output from "./output.js";
import tool from "./tool.js";
import reference from "./reference.js";
import legacyDebugger from "./legacy-debugger.js";

export const PANELS = Object.fromEntries([editor, output, tool, reference, legacyDebugger].map((p) => [p.kind, p]));
