// usage: ELC_DIST=dist node --import ./scripts/register.mjs scripts/run-entry.mjs Stem
import { pathToFileURL } from "node:url";
import path from "node:path";
const stem = process.argv[2];
await import(pathToFileURL(path.join(process.env.ELC_DIST, "m", stem + ".js")).href);
