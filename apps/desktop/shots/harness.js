// Loaded into the window only by shots/vite.config.ts. Imports each module
// take.mjs sends and posts back what it returns; a default export that is a
// function is called with the helpers below, which is what scenes.js's steps
// are written against.

const visible = (e) => e.offsetParent !== null || e.getClientRects().length > 0;
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CLICKABLE = "button, a, [role=button], [role=tab], [role=menuitem], [role=option], li, label, span, div";

/// The last visible element whose text is `text`, or failing that starts with
/// it. The last, because the innermost match comes after its ancestors.
function find(text, sel = CLICKABLE) {
  const all = $$(sel).filter(visible);
  const el =
    all.filter((e) => e.textContent.trim() === text).at(-1) ??
    all.filter((e) => e.textContent.trim().startsWith(text)).at(-1);
  if (!el) throw new Error(`nothing visible says "${text}"`);
  return el;
}

/// Wait for `test` to hold, for up to `ms`.
async function until(test, ms = 8000) {
  const end = Date.now() + ms;
  for (;;) {
    try {
      const v = test();
      if (v) return v;
    } catch {}
    if (Date.now() > end) throw new Error(`waited ${ms}ms for ${test}`);
    await sleep(100);
  }
}

/// A click as the pointer makes one: the events Base UI's menus listen for.
function click(target) {
  const el = typeof target === "string" ? find(target) : target;
  const r = el.getBoundingClientRect();
  const at = { bubbles: true, cancelable: true, button: 0, view: window, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 };
  el.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerType: "mouse", isPrimary: true }));
  el.dispatchEvent(new MouseEvent("mousedown", at));
  el.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerType: "mouse", isPrimary: true }));
  el.dispatchEvent(new MouseEvent("mouseup", at));
  el.dispatchEvent(new MouseEvent("click", at));
  return el;
}

function contextMenu(target) {
  const el = typeof target === "string" ? find(target) : target;
  const r = el.getBoundingClientRect();
  el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: r.x + 30, clientY: r.y + r.height / 2 }));
  return el;
}

function key(k, mods = {}, target = document.activeElement ?? document.body) {
  target.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...mods }));
}

/// Type into a React-controlled input: through the native setter, so React's
/// change tracking sees a new value.
function type(el, value) {
  if (typeof el === "string") el = $(el);
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
  el.dispatchEvent(new Event("input", { bubbles: true }));
  return el;
}

/// Move a pane's edge, by its separator's label, to `target` pixels wide: one
/// arrow key at a time, as a person with a keyboard would, since which way an
/// arrow moves the edge depends on which side the pane is on.
async function width(label, target) {
  const edge = $(`[role=separator][aria-label="${label}"]`);
  if (!edge) throw new Error(`no separator "${label}"`);
  const now = () => Number(edge.getAttribute("aria-valuenow"));
  const press = async (key) => {
    edge.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    await sleep(30);
  };
  // Which way ArrowRight moves this one: try it, then go back.
  const start = now();
  await press("ArrowRight");
  let grows = now() > start;
  if (now() === start) {
    await press("ArrowLeft");
    grows = now() < start;
  }
  for (let i = 0; i < 60 && Math.abs(now() - target) > 8; i++) {
    const before = now();
    await press((now() < target) === grows ? "ArrowRight" : "ArrowLeft");
    if (now() === before) break; // at its min or max
  }
  return now();
}

window.$shots = { $, $$, find, until, sleep, click, contextMenu, key, type, width };

import.meta.hot?.on("shot", async ({ id }) => {
  let result;
  try {
    const mod = await import(/* @vite-ignore */ `/__shot/mod/${id}.js?t=${Date.now()}`);
    result = mod.default;
    if (typeof result === "function") result = await result(window.$shots);
  } catch (e) {
    result = `ERR ${e?.message ?? e}`;
  }
  await fetch("/__shot/result", {
    method: "POST",
    body: JSON.stringify({ id, result: typeof result === "string" ? result : JSON.stringify(result ?? null) }),
  });
});
