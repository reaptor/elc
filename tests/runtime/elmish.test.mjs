import test from "node:test";
import assert from "node:assert/strict";
import { installDom, html } from "./fakedom.mjs";
import * as $ from "../../runtime/runtime.js";

const L = $.listOfArray;
const { Html, prop, Cmd, Program } = $;
const tick = () => new Promise(r => setTimeout(r, 5));

// Counter: Msg = Inc | Dec | Set n (tags 0,1,2)
const Inc = { $: 0 }, Dec = { $: 1 };
const counter = () => {
  const log = [];
  const init = () => [0, Cmd.none];
  const update = msg => n => {
    log.push(msg.$);
    return msg.$ === 0 ? [n + 1, Cmd.none] : msg.$ === 1 ? [n - 1, Cmd.none] : [msg._0, Cmd.none];
  };
  const view = n => dispatch => Html.div(L([
    Html.button(L([prop.onClick(() => dispatch(Dec)), prop.text("-")])),
    Html.span(String(n)),
    Html.button(L([prop.onClick(() => dispatch(Inc)), prop.text("+")])),
  ]));
  return { init, update, view, log };
};
const text = doc => doc.root.textContent;

test("counter: clicks dispatch, view re-renders, DOM reused", () => {
  const doc = installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  assert.equal(text(doc), "-0+");
  const app = doc.root.childNodes[0];
  const [dec, , inc] = app.childNodes;
  inc.fire("click"); inc.fire("click"); dec.fire("click");
  assert.equal(text(doc), "-1+");
  assert.strictEqual(doc.root.childNodes[0], app);
  assert.strictEqual(app.childNodes[2], inc);
  assert.equal($.currentProgram().getModel(), 1);
});

test("mounts into withReact id, falls back to #root then body", () => {
  const doc = installDom();
  const holder = doc.createElement("section");
  holder.id = "app";
  doc.body.appendChild(holder);
  const c = counter();
  Program.run(Program.withReactSynchronous("app", Program.mkProgram(c.init, c.update, c.view)));
  assert.equal(holder.textContent, "-0+");
  assert.equal(doc.root.childNodes.length, 0);
  const doc2 = installDom();
  Program.run(Program.withReactSynchronous("missing", Program.mkProgram(c.init, c.update, c.view)));
  assert.equal(doc2.root.textContent, "-0+");
  doc2.root.remove();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  assert.equal(doc2.body.textContent, "-0+");
});

test("mkSimple", () => {
  const doc = installDom();
  Program.run(Program.mkSimple(() => 5, msg => n => n + msg, n => d => Html.p(String(n))));
  assert.equal(text(doc), "5");
  $.currentProgram().dispatch(2);
  assert.equal(text(doc), "7");
});

test("cmds run (init, update), Cmd.ofMsg / batch / map", async () => {
  const doc = installDom();
  const init = () => [L([]), Cmd.ofMsg("start")];
  const update = msg => log => [
    $.cons(msg, log),
    msg === "start" ? Cmd.batch(L([Cmd.ofMsg("a"), Cmd.map(s => s + "!", Cmd.ofMsg("b")), Cmd.none])) : Cmd.none,
  ];
  Program.run(Program.mkProgram(init, update, log => d => Html.p(String($.List.length(log)))));
  assert.deepEqual($.listToArray($.currentProgram().getModel()).reverse(), ["start", "a", "b!"]);
  assert.equal(text(doc), "3");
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
    const p = $.currentProgram();
    p.dispatch("bad");
    assert.equal(p.getModel(), 0);
    p.dispatch("ok");
    assert.equal(p.getModel(), 1);
    p.dispatch("ok"); // view throws, model still advances
    p.dispatch("ok");
    assert.equal(p.getModel(), 3);
    assert.equal(errs.length, 2);
  } finally { console.error = orig; }
  assert.equal(document.root.textContent, "3");
});

test("batched rendering coalesces renders", async () => {
  const doc = installDom();
  let renders = 0;
  Program.run(Program.withReactBatched("root", Program.mkProgram(
    () => [0, Cmd.none],
    msg => n => [n + 1, Cmd.none],
    n => d => { renders++; return Html.p(String(n)); })));
  assert.equal(renders, 1);
  const d = $.currentProgram().dispatch;
  d(1); d(1); d(1);
  assert.equal(renders, 1);
  assert.equal(text(doc), "0");
  await tick();
  assert.equal(renders, 2);
  assert.equal(text(doc), "3");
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
  const doc = installDom();
  Program.run(Program.mkProgram(
    () => ["loading", Cmd.OfPromise.perform(() => Promise.resolve("done"), undefined, s => s)],
    msg => m => [msg, Cmd.none],
    m => d => Html.p(m)));
  assert.equal(text(doc), "loading");
  await tick();
  assert.equal(text(doc), "done");
});

test("Program.run twice re-mounts into a cleared container; old program stops", () => {
  const doc = installDom();
  const c = counter();
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  const first = $.currentProgram();
  const oldInc = doc.root.childNodes[0].childNodes[2];
  Program.run(Program.mkProgram(c.init, c.update, c.view));
  assert.equal(doc.root.childNodes.length, 1);
  assert.notStrictEqual($.currentProgram(), first);
  first.dispatch(Inc); // dead program ignores messages
  assert.equal(first.getModel(), 0);
  oldInc.fire("click"); // old listeners still bound to the dead program: no effect
  assert.equal(text(doc), "-0+");
  const newInc = doc.root.childNodes[0].childNodes[2];
  newInc.fire("click");
  assert.equal(text(doc), "-1+");
});

test("replace hot-swaps update/view keeping the model", () => {
  const doc = installDom();
  Program.run(Program.mkSimple(() => 1, m => n => n + 1, n => d => Html.p("v1:" + n)));
  const p = $.currentProgram();
  p.dispatch(0);
  assert.equal(text(doc), "v1:2");
  p.replace(() => [1, null], m => n => [n + 10, null], n => d => Html.p("v2:" + n));
  assert.equal(text(doc), "v2:2");
  p.dispatch(0);
  assert.equal(text(doc), "v2:12");
});
