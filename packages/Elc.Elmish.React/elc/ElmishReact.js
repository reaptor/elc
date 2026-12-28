// Elmish.React for elc: the React renderer of the Elmish loop. `withReact*` puts react-dom's createRoot and the
// mount point on the program; Elc.Elmish's loop renders with them.
import { createRoot } from "react-dom/client";
import { Program as Core } from "elc:Elc.Elmish/Elmish.js";

const withReact = batched => (id, program) => ({ ...program, mountId: id, batched, createRoot });

export const Program = {
  withReactBatched: withReact(true),
  withReactSynchronous: withReact(false),
  // Elmish.HMR's `Program.run`: the dev server's hot swap already keeps the model
  run: Core.run,
};
