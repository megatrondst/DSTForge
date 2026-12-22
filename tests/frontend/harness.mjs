import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..", "..");
const JS_DIR = path.join(REPO_ROOT, "assets", "static", "js");
const I18N_DIR = path.join(REPO_ROOT, "assets", "static", "i18n");

const I18N_BASE = Object.freeze({
  es: JSON.parse(fs.readFileSync(path.join(I18N_DIR, "es.json"), "utf8")),
  en: JSON.parse(fs.readFileSync(path.join(I18N_DIR, "en.json"), "utf8")),
});

export function cargarDiccionariosI18n() {
  return {
    es: { ...I18N_BASE.es },
    en: { ...I18N_BASE.en },
  };
}

export function crearClassList(clasesIniciales = []) {
  const set = new Set(clasesIniciales.filter(Boolean));
  return {
    add(...clases) {
      for (const c of clases) {
        if (c) set.add(String(c));
      }
    },
    remove(...clases) {
      for (const c of clases) {
        set.delete(String(c));
      }
    },
    toggle(clase, force) {
      const c = String(clase);
      if (force === undefined) {
        if (set.has(c)) {
          set.delete(c);
          return false;
        }
        set.add(c);
        return true;
      }
      if (force) {
        set.add(c);
        return true;
      }
      set.delete(c);
      return false;
    },
    contains(clase) {
      return set.has(String(clase));
    },
    toArray() {
      return Array.from(set);
    },
  };
}

export function crearElementoStub(tagName = "div", props = {}) {
  const attrs = new Map();
  if (props.attributes && typeof props.attributes === "object") {
    for (const [k, v] of Object.entries(props.attributes)) {
      attrs.set(k, String(v));
    }
  }
  const listeners = new Map();
  const children = [];
  const el = {
    tagName: String(tagName).toUpperCase(),
    id: props.id || "",
    className: props.className || "",
    textContent: props.textContent ?? "",
    innerHTML: props.innerHTML ?? "",
    title: props.title ?? "",
    placeholder: props.placeholder ?? "",
    value: props.value ?? "",
    checked: Boolean(props.checked),
    disabled: Boolean(props.disabled),
    readOnly: Boolean(props.readOnly),
    href: props.href ?? "",
    src: props.src ?? "",
    dataset: { ...(props.dataset || {}) },
    style: { ...(props.style || {}) },
    classList: crearClassList(
      props.classList || (props.className ? String(props.className).trim().split(/\s+/) : [])
    ),
    children,
    parentElement: null,
    get firstChild() {
      return children[0] || null;
    },
    setAttribute(nombre, valor) {
      attrs.set(String(nombre), String(valor));
      if (nombre === "id") el.id = String(valor);
      if (nombre === "title") el.title = String(valor);
      if (nombre === "placeholder") el.placeholder = String(valor);
      if (nombre.startsWith("data-")) {
        const camel = nombre
          .slice(5)
          .replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
        el.dataset[camel] = String(valor);
      }
    },
    getAttribute(nombre) {
      const k = String(nombre);
      return attrs.has(k) ? attrs.get(k) : null;
    },
    removeAttribute(nombre) {
      attrs.delete(String(nombre));
    },
    appendChild(child) {
      if (child && typeof child === "object") {
        child.parentElement = el;
      }
      children.push(child);
      return child;
    },
    insertBefore(child, ref) {
      if (child && typeof child === "object") {
        child.parentElement = el;
      }
      const idx = children.indexOf(ref);
      if (idx >= 0) children.splice(idx, 0, child);
      else children.unshift(child);
      return child;
    },
    remove() {
      if (el.parentElement && Array.isArray(el.parentElement.children)) {
        const idx = el.parentElement.children.indexOf(el);
        if (idx >= 0) el.parentElement.children.splice(idx, 1);
      }
      el.parentElement = null;
    },
    addEventListener(tipo, fn) {
      const list = listeners.get(tipo) || [];
      list.push(fn);
      listeners.set(tipo, list);
    },
    removeEventListener(tipo, fn) {
      const list = listeners.get(tipo);
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx >= 0) list.splice(idx, 1);
    },
    querySelector() {
      return null;
    },
    querySelectorAll() {
      return [];
    },
  };
  return el;
}

export function crearContextoFrontend(modulos = ["core.js"], opciones = {}) {
  const i18n = opciones.i18n ? opciones.i18n : cargarDiccionariosI18n();
  const elementosById = new Map(Object.entries(opciones.elementosById || {}));
  const queryMap = new Map(Object.entries(opciones.querySelectorAll || {}));
  const singleMap = new Map(Object.entries(opciones.querySelector || {}));
  const docListeners = new Map();
  const timers = new Set();

  if (opciones.sessionToken !== undefined && !singleMap.has('meta[name="session-token"]')) {
    singleMap.set('meta[name="session-token"]', { content: String(opciones.sessionToken) });
  }

  const documentStub = {
    documentElement: { lang: "es" },
    body: crearElementoStub("body"),
    querySelector(sel) {
      if (singleMap.has(sel)) return singleMap.get(sel);
      const list = queryMap.get(sel);
      if (Array.isArray(list) && list.length > 0) return list[0];
      return null;
    },
    querySelectorAll(sel) {
      const list = queryMap.get(sel);
      return Array.isArray(list) ? list : [];
    },
    getElementById(id) {
      return elementosById.has(id) ? elementosById.get(id) : null;
    },
    createElement(tag) {
      return crearElementoStub(tag);
    },
    addEventListener(tipo, fn) {
      const list = docListeners.get(tipo) || [];
      list.push(fn);
      docListeners.set(tipo, list);
    },
    removeEventListener(tipo, fn) {
      const list = docListeners.get(tipo);
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx >= 0) list.splice(idx, 1);
    },
  };

  const fetchStub =
    typeof opciones.fetch === "function"
      ? opciones.fetch
      : async (url) => {
          throw new Error(`fetch no mockeado en test: ${String(url)}`);
        };

  const safeSetTimeout = (fn, ms, ...args) => {
    const id = setTimeout(() => {
      timers.delete(id);
      fn(...args);
    }, ms);
    if (typeof id.unref === "function") id.unref();
    timers.add(id);
    return id;
  };
  const safeClearTimeout = (id) => {
    timers.delete(id);
    clearTimeout(id);
  };
  const safeSetInterval = (fn, ms, ...args) => {
    const id = setInterval(fn, ms, ...args);
    if (typeof id.unref === "function") id.unref();
    timers.add(id);
    return id;
  };
  const safeClearInterval = (id) => {
    timers.delete(id);
    clearInterval(id);
  };

  const sandbox = {
    document: documentStub,
    fetch: fetchStub,
    AbortController,
    URLSearchParams,
    URL,
    Date,
    Intl,
    console,
    setTimeout: safeSetTimeout,
    clearTimeout: safeClearTimeout,
    setInterval: safeSetInterval,
    clearInterval: safeClearInterval,
    I18N: i18n,
    ...(opciones.globals || {}),
  };
  sandbox.window = sandbox;
  sandbox.globalThis = sandbox;

  const ctx = vm.createContext(sandbox);

  const listaModulos = ["core.js"];
  for (const mod of modulos) {
    if (!listaModulos.includes(mod)) listaModulos.push(mod);
  }

  for (const mod of listaModulos) {
    const archivo = path.join(JS_DIR, mod);
    const codigo = fs.readFileSync(archivo, "utf8");
    vm.runInContext(codigo, ctx, { filename: `assets/static/js/${mod}` });
  }

  const evalExpr = (expr) => vm.runInContext(expr, ctx);

  const limpiar = () => {
    for (const id of timers) {
      clearTimeout(id);
      clearInterval(id);
    }
    timers.clear();
  };

  return {
    ctx,
    document: documentStub,
    i18n,
    evalExpr,
    limpiar,
    setQuerySelector(sel, el) {
      singleMap.set(sel, el);
    },
    setQuerySelectorAll(sel, lista) {
      queryMap.set(sel, lista);
    },
    setElementById(id, el) {
      elementosById.set(id, el);
    },
  };
}
