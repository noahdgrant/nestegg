// Runs before every plugin. Defines `plugin` (what the plugin exports) and `nestegg`
// (what the plugin can call). Host functions pass JSON strings both ways.
globalThis.plugin = { commands: {} };

const __ne_unwrap = (s) => {
  const r = JSON.parse(s);
  if (r.error !== undefined) throw new Error(r.error);
  return r.ok;
};

globalThis.nestegg = Object.freeze({
  /** Read-only SQL over v_* views and views published by plugins. Returns rows. */
  query: (sql) => __ne_unwrap(__ne_query(String(sql))),
  /** Call a core action listed in the manifest's permissions. */
  action: (name, args) =>
    __ne_unwrap(__ne_action(String(name), JSON.stringify(args ?? {}))),
  /** This plugin's own documents, grouped in collections. Changes are undoable. */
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
    if (typeof plugin.parse !== "function") throw new Error("this plugin has no parse()");
    r = plugin.parse(a.text, a.options ?? {});
  } else if (fn === "onEvent") {
    if (typeof plugin.onEvent !== "function") throw new Error("this plugin has no onEvent()");
    r = plugin.onEvent(a.name, a.payload);
  } else if (fn === "command") {
    const c = plugin.commands[a.command];
    if (typeof c !== "function") {
      const known = Object.keys(plugin.commands).join(", ") || "none";
      throw new Error(`unknown command '${a.command}' (commands: ${known})`);
    }
    r = c(a.args ?? {});
  } else if (fn === "migrate") {
    if (typeof plugin.migrate !== "function") {
      throw new Error(`its data is version ${a.from} and the manifest's data_version is ${a.to}, but main.js sets no plugin.migrate`);
    }
    r = plugin.migrate(a.from, a.to);
  } else if (fn === "commands") {
    r = Object.keys(plugin.commands);
  } else {
    throw new Error(`unknown entry point ${fn}`);
  }
  return JSON.stringify(r === undefined ? null : r);
};
