import test from "node:test";
import assert from "node:assert/strict";
import { installDom } from "../../tests/runtime/fakedom.mjs";
import { installReact, textOf, findAll } from "./fakereact.mjs";
import * as $ from "elc:runtime";
import { Html, prop } from "../Elc.Feliz/elc/Feliz.js";
import { Cmd, Sub, Program as Core, currentProgram } from "../Elc.Elmish/elc/Elmish.js";
import { Program as ReactProgram } from "../Elc.Elmish.React/elc/ElmishReact.js";

// What most tests run: the loop of Elc.Elmish with the renderer of Elc.Elmish.React, mounted at #root unless the
// test mounts it itself.
const Program = { ...Core, ...ReactProgram, run: p => Core.run(p.createRoot ? p : ReactProgram.withReactSynchronous("root", p)) };

const roots = installReact();
const L = $.listOfArray;
const tick = () => new Promise(r => setTimeout(r, 5));
const lastRoot = () => roots[roots.length - 1];
const text = () => textOf(lastRoot().tree);
const buttons = () => findAll(lastRoot().tree, e => e.type === "button");

// Counter: Msg = Inc | Dec (tags 0, 1)
const Inc = { $: 0 }, Dec = { $: 1 };
const counter = () => {
  const log = [];
  const init = () => [0, Cmd.none];
  const update = msg => n => {
    log.push(msg.$);
    return msg.$ === 0 ? [n + 1, Cmd.none] : [n - 1, Cmd.none];
  };
  const view = n => dispatch => Html.div(L([
    Html.button(L([prop.onClick(() => dispatch(Dec)), prop.text("-")])),
    Html.span(String(n)),
    Html.button(L([prop.onClick(() => dispatch(Inc)), prop.text("+")])),
  ]));
  return { init, update, view, log };
};

test("counter: clicks dispatch and the view is rendered into a React root", () => {
  const doc = installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const root = lastRoot();
  assert.strictEqual(root.container, doc.root);
  assert.equal(typeof root.options.onUncaughtError, "function");
  assert.equal(text(), "-0+");
  const [dec, inc] = buttons();
  inc.props.onClick({}); inc.props.onClick({}); dec.props.onClick({});
  assert.equal(text(), "-1+");
  assert.equal(root.renders, 4);
  assert.equal(currentProgram().getModel(), 1);
  assert.deepEqual(c.log, [0, 0, 1]);
});

test("mounts into the withReact id, else #root, else a new div", () => {
  const doc = installDom();
  const holder = doc.createElement("section");
  holder.id = "app";
  doc.body.appendChild(holder);
  const c = counter();
  Program.run(Program.withReactSynchronous("app", Program.mkProgram(c.init, c.update, c.view)));
  assert.strictEqual(lastRoot().container, holder);
  Program.run(Program.withReactSynchronous("missing", Program.mkProgram(c.init, c.update, c.view)));
  assert.strictEqual(lastRoot().container, doc.root);
  doc.root.remove();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const div = lastRoot().container;
  assert.equal(div.tagName.toLowerCase(), "div");
  assert.strictEqual(div.parentNode, doc.body);
});

test("mkSimple", () => {
  installDom();
  Program.run(Program.mkSimple(() => 5, msg => n => n + msg, n => d => Html.p(String(n))));
  assert.equal(text(), "5");
  currentProgram().dispatch(2);
  assert.equal(text(), "7");
});

test("cmds run (init, update), Cmd.ofMsg / batch / map", () => {
  installDom();
  const init = () => [L([]), Cmd.ofMsg("start")];
  const update = msg => log => [
    $.cons(msg, log),
    msg === "start" ? Cmd.batch(L([Cmd.ofMsg("a"), Cmd.map(s => s + "!", Cmd.ofMsg("b")), Cmd.none])) : Cmd.none,
  ];
  Program.run(Program.mkProgram(init, update, log => d => Html.p(String($.List.length(log)))));
  assert.deepEqual($.listToArray(currentProgram().getModel()).reverse(), ["start", "a", "b!"]);
  assert.equal(text(), "3");
});

test("dispatch during update is queued, not re-entrant", () => {
  installDom();
  const order = [];
  let d;
  Program.run(Program.mkProgram(
    () => [0, L([dispatch => { d = dispatch; }])],
    msg => n => {
      order.push("start:" + msg);
      if (msg === "x") d("y");
      order.push("end:" + msg);
      return [n + 1, Cmd.none];
    },
    n => dispatch => Html.p(String(n))));
  d("x");
  assert.deepEqual(order, ["start:x", "end:x", "start:y", "end:y"]);
});

test("errors in update and view are logged and do not kill the loop", () => {
  installDom();
  const errs = [];
  const orig = console.error;
  console.error = (...a) => errs.push(a);
  try {
    Program.run(Program.mkProgram(
      () => [0, Cmd.none],
      msg => n => { if (msg === "bad") throw new Error("boom"); return [n + 1, Cmd.none]; },
      n => d => { if (n === 2) throw new Error("view boom"); return Html.p(String(n)); }));
    const p = currentProgram();
    p.dispatch("bad");
    assert.equal(p.getModel(), 0);
    p.dispatch("ok");
    assert.equal(p.getModel(), 1);
    p.dispatch("ok"); // view throws, model still advances
    p.dispatch("ok");
    assert.equal(p.getModel(), 3);
    assert.equal(errs.length, 2);
    lastRoot().options.onUncaughtError(new Error("from a component"));
    assert.equal(errs.length, 3);
  } finally { console.error = orig; }
  assert.equal(text(), "3");
});

test("batched rendering coalesces renders", async () => {
  installDom();
  let renders = 0;
  Program.run(Program.withReactBatched("root", Program.mkProgram(
    () => [0, Cmd.none],
    msg => n => [n + 1, Cmd.none],
    n => d => { renders++; return Html.p(String(n)); })));
  assert.equal(renders, 1);
  const d = currentProgram().dispatch;
  d(1); d(1); d(1);
  assert.equal(renders, 1);
  assert.equal(text(), "0");
  await tick();
  assert.equal(renders, 2);
  assert.equal(text(), "3");
});

test("Cmd.OfFunc either/perform/attempt", () => {
  const dispatched = [];
  const run = cmd => $.listToArray(cmd).forEach(sub => sub(m => dispatched.push(m)));
  const ok = x => x * 2, boom = () => { throw new Error("bad"); };
  run(Cmd.OfFunc.either(x => x + 1, 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfFunc.either(boom, 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfFunc.perform(ok, 4, r => ["perf", r]));
  run(Cmd.OfFunc.perform(boom, 4, r => ["perf", r])); // swallowed
  run(Cmd.OfFunc.attempt(ok, 4, e => ["att", e.message])); // nothing on success
  run(Cmd.OfFunc.attempt(boom, 4, e => ["att", e.message]));
  assert.deepEqual(dispatched, [["ok", 2], ["err", "bad"], ["perf", 8], ["att", "bad"]]);
});

test("Cmd.OfPromise and Cmd.OfAsync", async () => {
  const dispatched = [];
  const run = cmd => $.listToArray(cmd).forEach(sub => sub(m => dispatched.push(m)));
  run(Cmd.OfPromise.either(x => Promise.resolve(x + 1), 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfPromise.either(() => Promise.reject(new Error("nope")), 1, r => ["ok", r], e => ["err", e.message]));
  run(Cmd.OfPromise.perform(x => Promise.resolve(x), 5, r => ["perf", r]));
  run(Cmd.OfPromise.attempt(() => Promise.reject(new Error("pa")), 0, e => ["att", e.message]));
  run(Cmd.OfPromise.either(() => { throw new Error("sync"); }, 0, r => r, e => ["err", e.message]));
  const asyncTask = x => $.asyncCold(async () => x * 3);
  run(Cmd.OfAsync.either(asyncTask, 2, r => ["aok", r], e => ["aerr", e.message]));
  run(Cmd.OfAsync.perform(asyncTask, 3, r => ["aperf", r]));
  run(Cmd.OfAsync.attempt(() => () => Promise.reject(new Error("ae")), 0, e => ["aatt", e.message]));
  await tick();
  const key = m => JSON.stringify(m);
  assert.deepEqual(dispatched.map(key).sort(), [["ok", 2], ["err", "nope"], ["perf", 5], ["att", "pa"], ["err", "sync"],
    ["aok", 6], ["aperf", 9], ["aatt", "ae"]].map(key).sort());
});

test("async cmd results flow back into the model", async () => {
  installDom();
  Program.run(Program.mkProgram(
    () => ["loading", Cmd.OfPromise.perform(() => Promise.resolve("done"), undefined, s => s)],
    msg => m => [msg, Cmd.none],
    m => d => Html.p(m)));
  assert.equal(text(), "loading");
  await tick();
  assert.equal(text(), "done");
});

test("Program.run twice unmounts the old root; the old program stops", () => {
  installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const first = currentProgram();
  const firstRoot = lastRoot();
  const [, oldInc] = buttons();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  assert.ok(firstRoot.unmounted);
  assert.notStrictEqual(lastRoot(), firstRoot);
  assert.notStrictEqual(currentProgram(), first);
  first.dispatch(Inc); // dead program ignores messages
  assert.equal(first.getModel(), 0);
  oldInc.props.onClick({}); // handlers of the old view belong to the dead program
  assert.equal(text(), "-0+");
  buttons()[1].props.onClick({});
  assert.equal(text(), "-1+");
});

test("hot swap keeps the model and re-renders into the same root", () => {
  installDom();
  Program.run(Program.mkSimple(() => 1, m => n => n + 1, n => d => Html.p("v1:" + n)));
  const root = lastRoot();
  currentProgram().dispatch(0);
  assert.equal(text(), "v1:2");
  // what a hot update does: the new entry module runs Program.run again with __elc_hot = "swap"
  globalThis.__elc_hot = "swap";
  Program.run(Program.mkSimple(() => 100, m => n => n + 10, n => d => Html.p("v2:" + n)));
  assert.strictEqual(lastRoot(), root);
  assert.equal(text(), "v2:2");
  currentProgram().dispatch(0);
  assert.equal(text(), "v2:12");
  assert.ok(!root.unmounted);
});

// ---------------------------------------------------------------- subscriptions (Elmish 4+)
// A subscription is [id: string list, subscribe: dispatch => IDisposable]; `subscribe model` is diffed by id.
const ids = (...parts) => L(parts);
const recorder = () => {
  const log = [];
  const sub = (name, onStart) => dispatch => {
    log.push("start " + name);
    if (onStart) onStart(dispatch);
    return { Dispose() { log.push("stop " + name); } };
  };
  return { log, sub };
};

test("Cmd.ofEffect runs the effect with dispatch", () => {
  installDom();
  Program.run(Program.mkProgram(
    () => [0, Cmd.ofEffect(dispatch => dispatch(5))],
    msg => n => [n + msg, Cmd.none],
    n => d => Html.p(String(n))));
  assert.equal(text(), "5");
});

test("subscriptions start after init, follow the model and stop with the program", () => {
  installDom();
  const r = recorder();
  const subscribe = n => n < 2 ? L([[ids("a"), r.sub("a")]]) : L([[ids("b"), r.sub("b")]]);
  Program.run(Program.withSubscription(subscribe, Program.mkSimple(() => 0, m => n => n + 1, n => d => Html.p(String(n)))));
  assert.deepEqual(r.log, ["start a"]);
  currentProgram().dispatch(0); // 1: same id, nothing restarts
  assert.deepEqual(r.log, ["start a"]);
  currentProgram().dispatch(0); // 2: a stops, b starts
  assert.deepEqual(r.log, ["start a", "stop a", "start b"]);
  currentProgram().stop();
  assert.deepEqual(r.log, ["start a", "stop a", "start b", "stop b"]);
});

test("a subscription dispatches into the loop", () => {
  installDom();
  let fire;
  const subscribe = () => L([[ids("ticks"), dispatch => { fire = () => dispatch(1); return { Dispose() {} }; }]]);
  Program.run(Program.withSubscription(subscribe, Program.mkSimple(() => 0, m => n => n + m, n => d => Html.p(String(n)))));
  fire(); fire();
  assert.equal(text(), "2");
});

test("Sub.none, Sub.batch and Sub.map (ids get the prefix, messages are mapped)", () => {
  installDom();
  const r = recorder();
  const child = L([[ids("timer"), r.sub("child", dispatch => dispatch("tick"))]]);
  const subscribe = () => Sub.batch(L([Sub.none, Sub.map("page", m => "page:" + m, child), L([[ids("own"), r.sub("own")]])]));
  const seen = [];
  Program.run(Program.withSubscription(subscribe, Program.mkSimple(() => 0, m => n => { seen.push(m); return n + 1; }, n => d => Html.p(String(n)))));
  assert.deepEqual(seen, ["page:tick"]);
  assert.deepEqual(r.log, ["start child", "start own"]);
  assert.deepEqual($.listToArray(Sub.map("page", m => m, child)).map(s => $.listToArray(s[0])), [["page", "timer"]]);
});

test("withSubscription twice keeps both; a duplicate id is started once", () => {
  installDom();
  const r = recorder();
  const p0 = Program.mkSimple(() => 0, m => n => n, n => d => Html.p(String(n)));
  const p1 = Program.withSubscription(() => L([[ids("x"), r.sub("first")]]), p0);
  const p2 = Program.withSubscription(() => L([[ids("y"), r.sub("second")], [ids("x"), r.sub("duplicate")]]), p1);
  const errs = [];
  const orig = console.error;
  console.error = (...a) => errs.push(a);
  try { Program.run(p2); } finally { console.error = orig; }
  assert.deepEqual(r.log, ["start first", "start second"]);
});

test("withErrorHandler receives (message, exception) instead of the console", () => {
  installDom();
  const seen = [];
  const errs = [];
  const orig = console.error;
  console.error = (...a) => errs.push(a);
  try {
    const program = Program.mkProgram(
      () => [0, Cmd.none],
      msg => n => { if (msg === "bad") throw new Error("boom"); return [n + 1, Cmd.none]; },
      n => d => Html.p(String(n)));
    Program.run(Program.withErrorHandler(([text, ex]) => seen.push([text, ex.message]), program));
    currentProgram().dispatch("bad");
    currentProgram().dispatch("ok");
  } finally { console.error = orig; }
  assert.equal(seen.length, 1);
  assert.equal(seen[0][1], "boom");
  assert.equal(errs.length, 0);
  assert.equal(text(), "1");
});

test("hot swap restarts the subscriptions from the new module", () => {
  installDom();
  const r = recorder();
  const prog = tag => Program.withSubscription(() => L([[ids("s"), r.sub(tag)]]), Program.mkSimple(() => 1, m => n => n + 1, n => d => Html.p(tag + ":" + n)));
  Program.run(prog("v1"));
  globalThis.__elc_hot = "swap";
  Program.run(prog("v2"));
  // same id, but the old closure belongs to the replaced module
  assert.deepEqual(r.log, ["start v1", "stop v1", "start v2"]);
  assert.equal(text(), "v2:1");
});

test("without a renderer the view is called and nothing is mounted, as in Elmish", () => {
  installDom();
  const before = roots.length;
  const viewed = [];
  Core.run(Core.mkSimple(() => 1, m => n => n + m, n => d => { viewed.push(n); return Html.p(String(n)); }));
  currentProgram().dispatch(2);
  assert.deepEqual(viewed, [1, 3]);
  assert.equal(roots.length, before);
});

test("Elmish.HMR's Program.run is the loop's own: the dev server keeps the model across a hot swap", () => {
  assert.strictEqual(ReactProgram.run, Core.run);
});
