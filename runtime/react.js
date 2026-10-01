// The React-backed part of the runtime: Feliz DSL + Elmish loop, wired to the project's npm react/react-dom.
// Compiled modules import this only when they use Feliz/Elmish, so programs without a UI never load React.
// /_elc/npm/* are the entry stubs that elc pre-bundles from node_modules with Rolldown (src/deps.rs).
import { createElement, Fragment } from "/_elc/npm/react.js";
import { createRoot } from "/_elc/npm/react-dom/client.js";
import { setReact } from "./feliz.js";
import { setCreateRoot } from "./elmish.js";

setReact({ createElement, Fragment });
setCreateRoot(createRoot);

export * from "./feliz.js";
export * from "./elmish.js";
