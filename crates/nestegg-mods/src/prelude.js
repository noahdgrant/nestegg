// Runs before every mod. Defines `mod` (what the mod exports) and `nestegg`
// (what the mod can call). Host functions pass JSON strings both ways.
globalThis.mod = { commands: {} };

const __ne_unwrap = (s) => {
  const r = JSON.parse(s);
  if (r.error !== undefined) throw new Error(r.error);
  return r.ok;
};

globalThis.nestegg = Object.freeze({
  /** Read-only SQL over v_* views and views published by mods. Returns rows. */
  query: (sql) => __ne_unwrap(__ne_query(String(sql))),
  /** Call a core action listed in the manifest's permissions. */
  action: (name, args) =>
    __ne_unwrap(__ne_action(String(name), JSON.stringify(args ?? {}))),
  /** This mod's own documents, grouped in collections. Changes are undoable. */
  db: Object.freeze({
    get: (collection, key) => __ne_unwrap(__ne_db_get(String(collection), String(key))),
    put: (collection, key, value) =>
      __ne_unwrap(__ne_db_put(String(collection), String(key), JSON.stringify(value))),
    delete: (collection, key) => __ne_unwrap(__ne_db_delete(String(collection), String(key))),
    /** All documents as [{key, value}], ordered by key. */
    list: (collection) => __ne_unwrap(__ne_db_list(String(collection))),
  }),
  log: (...args) =>
    __ne_log(args.map((a) => (typeof a === "string" ? a : JSON.stringify(a))).join(" ")),
});

globalThis.__ne_call = (fn, argsJson) => {
  const a = JSON.parse(argsJson);
  let r;
  if (fn === "parse") {
    if (typeof mod.parse !== "function") throw new Error("this mod has no parse()");
    r = mod.parse(a.text, a.options ?? {});
  } else if (fn === "onEvent") {
    if (typeof mod.onEvent !== "function") throw new Error("this mod has no onEvent()");
    r = mod.onEvent(a.name, a.payload);
  } else if (fn === "command") {
    const c = mod.commands[a.command];
    if (typeof c !== "function") {
      const known = Object.keys(mod.commands).join(", ") || "none";
      throw new Error(`unknown command '${a.command}' (commands: ${known})`);
    }
    r = c(a.args ?? {});
  } else if (fn === "commands") {
    r = Object.keys(mod.commands);
  } else {
    throw new Error(`unknown entry point ${fn}`);
  }
  return JSON.stringify(r === undefined ? null : r);
};
