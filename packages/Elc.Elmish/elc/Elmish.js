// Elmish-compatible program loop + Cmd and Sub modules. Cmd = F# list of effects; effect = dispatch => void.
// Sub = F# list of [id: string list, subscribe: dispatch => IDisposable] (Elmish 4+); IDisposable = { Dispose() }.
// The loop knows no renderer: `Program.withReactBatched` / `withReactSynchronous` (Elc.Elmish.React) put one on the
// program as `createRoot`. Without one the view is still called and its result dropped, as Elmish's default does.
import { listToArray, listOfArray } from "elc:runtime";

// default error handler (Program.withErrorHandler replaces it): [message, exception], as Elmish passes them
const logErr = ([what, e]) => console.error(what || "elc:", e);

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
  ofEffect: ofSub,
  ofMsg: msg => ofSub(dispatch => dispatch(msg)),
  batch: cmds => { const out = []; for (const c of listToArray(cmds)) out.push(...listToArray(c)); return listOfArray(out); },
  map: (f, cmd) => listOfArray(listToArray(cmd).map(sub => dispatch => sub(m => dispatch(f(m))))),
  OfFunc: family(sync),
  OfPromise: family((t, a, ok, err) => promised(startPromise, t, a, ok, err)),
  OfAsync: family((t, a, ok, err) => promised(startAsync, t, a, ok, err)),
};

// ---------------------------------------------------------------- Sub
const subKey = id => listToArray(id).join("/");

export const Sub = {
  none: null,
  batch: subs => { const out = []; for (const s of listToArray(subs)) out.push(...listToArray(s)); return listOfArray(out); },
  map: (idPrefix, f, sub) => listOfArray(listToArray(sub).map(([id, subscribe]) =>
    [{ h: idPrefix, t: id }, dispatch => subscribe(m => dispatch(f(m)))])),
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

const noRenderer = { render() {}, unmount() {} };

function mount(program, onError) {
  if (!program.createRoot) return noRenderer;
  const root = program.createRoot(findContainer(program.mountId), { onUncaughtError: (e) => onError(["elc: error while rendering", e]) });
  return { render: el => root.render(el), unmount: () => root.unmount() };
}

function start(program) {
  const hot = globalThis.__elc_hot;
  globalThis.__elc_hot = undefined;
  if (hot === "swap" && current) { current.replace(program); return; }
  if (current) current.stop();
  let { init, update, view: viewFn, subscribe, onError } = program;
  const fail = (what, e) => { try { onError([what, e]); } catch (e2) { logErr(["elc: error in the error handler", e2]); } };
  const view = mount(program, ([what, e]) => fail(what, e));
  let model, dead = false, processing = false, renderPending = false;
  const queue = [];
  // running subscriptions: key (the joined id) -> IDisposable
  let active = new Map();

  const render = () => {
    renderPending = false;
    if (dead) return;
    try { view.render(viewFn(model)(dispatch)); } catch (e) { fail("elc: error in view", e); }
  };
  const stopSub = (key, d) => {
    try { if (d && typeof d.Dispose === "function") d.Dispose(); } catch (e) { fail("elc: error stopping subscription " + key, e); }
  };
  // start the subscriptions `subscribe model` asks for that are not running, stop the ones it no longer lists
  const syncSubs = () => {
    if (dead || !subscribe) return;
    let wanted;
    try { wanted = listToArray(subscribe(model)); } catch (e) { fail("elc: error in subscribe", e); return; }
    // as Elmish does: stop what is gone first, then start what is new
    const keep = new Map(), toStart = [];
    for (const [id, sub] of wanted) {
      const key = subKey(id);
      if (keep.has(key) || toStart.some(([k]) => k === key)) { fail("elc: duplicate subscription id " + key, new Error("Duplicate SubId")); continue; }
      if (active.has(key)) keep.set(key, active.get(key)); else toStart.push([key, sub]);
    }
    for (const [key, d] of active) if (!keep.has(key)) stopSub(key, d);
    active = keep;
    for (const [key, sub] of toStart) {
      try { active.set(key, sub(dispatch)); } catch (e) { fail("elc: error starting subscription " + key, e); }
    }
  };
  const stopSubs = () => { for (const [key, d] of active) stopSub(key, d); active = new Map(); };
  const requestRender = () => {
    if (program.batched) { if (!renderPending) { renderPending = true; scheduleFn(render); } } else render();
  };
  const exec = cmd => {
    for (let l = cmd; l != null; l = l.t) {
      try { l.h(dispatch); } catch (e) { fail("elc: error in command", e); }
    }
  };
  const drain = () => {
    processing = true;
    for (let i = 0; i < queue.length; i++) { // queue may grow while draining (dispatch inside update/cmds)
      try {
        const r = update(queue[i])(model);
        model = r[0];
        exec(r[1]);
      } catch (e) { fail("elc: error in update", e); }
      syncSubs();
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
    stop() { stopSubs(); dead = true; view.unmount(); if (current === self) current = null; if (typeof window !== "undefined" && window.__elc_program === self) window.__elc_program = null; },
    // hot swap: keep the model, use the new module's functions (and init for `restart`). Subscriptions restart
    // even when their ids are unchanged: the running ones are closures of the module that was replaced.
    replace(p) {
      stopSubs();
      init = p.init; update = p.update; viewFn = p.view; subscribe = p.subscribe; onError = p.onError;
      render();
      syncSubs();
    },
    restart() { const r = init(undefined); model = r[0]; render(); exec(r[1]); },
  };
  if (typeof window !== "undefined") window.__elc_program = self;

  const r = init(undefined);
  model = r[0];
  render();
  processing = true; // messages dispatched by the initial cmds and subscriptions are queued, then drained in order
  syncSubs();
  exec(r[1]);
  drain();
}

const defaults = { mountId: null, batched: false, createRoot: null, subscribe: null, onError: logErr };

export const Program = {
  mkProgram: (init, update, view) => ({ init, update, view, ...defaults }),
  mkSimple: (init, update, view) => ({
    init: arg => [init(arg), null],
    update: msg => model => [update(msg)(model), null],
    view, ...defaults,
  }),
  // like Elmish: added to the subscriptions the program already has
  withSubscription: (subscribe, program) => {
    const prev = program.subscribe;
    return { ...program, subscribe: prev ? model => Sub.batch(listOfArray([prev(model), subscribe(model)])) : subscribe };
  },
  withErrorHandler: (onError, program) => ({ ...program, onError }),
  run: start,
};
