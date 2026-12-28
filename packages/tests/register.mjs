// usage: node --import ./register.mjs --test *.test.mjs
import { register } from "node:module";
register("./hooks.mjs", import.meta.url);
