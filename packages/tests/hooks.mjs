// Node ESM resolve hook for the package tests: what a package's JavaScript imports resolves to this repository's
// files, and React to a fake, the way elc's bundler resolves them to the staged files and node_modules.
import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const file = (...parts) => pathToFileURL(path.join(here, ...parts)).href;

export async function resolve(specifier, context, nextResolve) {
  if (specifier === "elc:runtime") return nextResolve(file("..", "..", "runtime", "runtime.js"), context);
  if (specifier.startsWith("elc:")) {
    const [id, ...rest] = specifier.slice(4).split("/");
    return nextResolve(file("..", id, "elc", ...rest), context);
  }
  if (specifier === "react" || specifier === "react-dom/client") return nextResolve(file("fakereact.mjs"), context);
  return nextResolve(specifier, context);
}
