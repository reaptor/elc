// Elmish-compatible program loop + Cmd module. Cmd = F# list of Sub; Sub = dispatch => void.
// The view is rendered with React: createRoot is injected by runtime/react.js (setCreateRoot), so tests can use a fake.
import { listToArray, listOfArray } from "./core.js";

let createRoot = null;
/** Install react-dom's createRoot. */
export function setCreateRoot(f) { createRoot = f; }

const logErr = (e, what) => console.error(what || "elc:", e);

// ---------------------------------------------------------------- Cmd
const ofSub = sub => ({ h: sub, t: null });

// Command runners: run task(arg), then dispatch ok(result) / err(exception) (null callback = ignore that outcome).
function sync(task, arg, ok, err) {
  return ofSub(dispatch => {
    let r;
    try { r = task(arg); } catch (e) { if (err) dispatch(err(e)); return; }
    if (ok) dispatch(ok(r));
  });
}
function promised(start, task, arg, ok, err) {
  return ofSub(dispatch => {
    let p;
    try { p = start(task, arg); } catch (e) { if (err) dispatch(err(e)); return; }
    p.then(r => { if (ok) dispatch(ok(r)); }, e => { if (err) dispatch(err(e)); });
  });
}
const startPromise = (task, arg) => task(arg);
const startAsync = (task, arg) => task(arg)();

// `family` builds either/perform/attempt for a given runner
const family = run => ({
  either: (task, arg, ofSuccess, ofError) => run(task, arg, ofSuccess, ofError),
  perform: (task, arg, ofSuccess) => run(task, arg, ofSuccess, null),
  attempt: (task, arg, ofError) => run(task, arg, null, ofError),
});

export const Cmd = {
  none: null,
  ofSub,
  ofMsg: msg => ofSub(dispatch => dispatch(msg)),
  batch: cmds => { const out = []; for (const c of listToArray(cmds)) out.push(...listToArray(c)); return listOfArray(out); },
  map: (f, cmd) => listOfArray(listToArray(cmd).map(sub => dispatch => sub(m => dispatch(f(m))))),
  OfFunc: family(sync),
  OfPromise: family((t, a, ok, err) => promised(startPromise, t, a, ok, err)),
  OfAsync: family((t, a, ok, err) => promised(startAsync, t, a, ok, err)),
};

// ---------------------------------------------------------------- Program
let current = null;
export const currentProgram = () => current;

const scheduleFn = f => (typeof requestAnimationFrame === "function" ? requestAnimationFrame(f) : setTimeout(f, 0));

// mount point: the Program.withReactBatched/withReactSynchronous id, else #root, else a new <div> (React warns about body)
function findContainer(id) {
  const doc = globalThis.document;
  const el = (id && doc.getElementById(id)) || doc.getElementById("root");
  if (el) return el;
  const div = doc.createElement("div");
  doc.body.appendChild(div);
  return div;
}

function mount(container) {
  if (createRoot === null) throw new Error("elc: React is not loaded (runtime/react.js was not imported)");
  const root = createRoot(container, { onUncaughtError: (e) => logErr(e, "elc: error while rendering") });
  return { render: el => root.render(el), unmount: () => root.unmount() };
}

function start(program) {
  const hot = globalThis.__elc_hot;
  globalThis.__elc_hot = undefined;
  if (hot === "swap" && current) { current.replace(program.init, program.update, program.view); return; }
  if (current) current.stop();
  const container = findContainer(program.mountId);
  const view = mount(container);
  let { init, update, view: viewFn } = program;
  let model, dead = false, processing = false, renderPending = false;
  const queue = [];

  const render = () => {
    renderPending = false;
    if (dead) return;
    try { view.render(viewFn(model)(dispatch)); } catch (e) { logErr(e, "elc: error in view"); }
  };
  const requestRender = () => {
    if (program.batched) { if (!renderPending) { renderPending = true; scheduleFn(render); } } else render();
  };
  const exec = cmd => {
    for (let l = cmd; l != null; l = l.t) {
      try { l.h(dispatch); } catch (e) { logErr(e, "elc: error in command"); }
    }
  };
  const drain = () => {
    processing = true;
    for (let i = 0; i < queue.length; i++) { // queue may grow while draining (dispatch inside update/cmds)
      try {
        const r = update(queue[i])(model);
        model = r[0];
        exec(r[1]);
      } catch (e) { logErr(e, "elc: error in update"); }
      if (!program.batched) requestRender();
    }
    queue.length = 0;
    processing = false;
    if (program.batched) requestRender();
  };
  function dispatch(msg) {
    if (dead) return;
    queue.push(msg);
    if (!processing) drain();
  }

  const self = current = {
    getModel: () => model,
    dispatch,
    stop() { dead = true; view.unmount(); if (current === self) current = null; if (typeof window !== "undefined" && window.__elc_program === self) window.__elc_program = null; },
    // hot swap: keep the model, use new update/view (and init for `restart`)
    replace(newInit, newUpdate, newView) { init = newInit; update = newUpdate; viewFn = newView; render(); },
    restart() { const r = init(undefined); model = r[0]; render(); exec(r[1]); },
  };
  if (typeof window !== "undefined") window.__elc_program = self;

  const r = init(undefined);
  model = r[0];
  render();
  processing = true; // messages dispatched by the initial cmds are queued, then drained in order
  exec(r[1]);
  drain();
}

const React = mode => (id, program) => ({ ...program, mountId: id, batched: mode });

export const Program = {
  mkProgram: (init, update, view) => ({ init, update, view, mountId: null, batched: false }),
  mkSimple: (init, update, view) => ({
    init: arg => [init(arg), null],
    update: msg => model => [update(msg)(model), null],
    view, mountId: null, batched: false,
  }),
  withReactBatched: React(true),
  withReactSynchronous: React(false),
  run: start,
};
