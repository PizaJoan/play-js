// Adds console, timers, fetch and structuredClone to a script's global object. Runs in a realm of its
// own, out of reach of scripts that change Array.prototype or JSON. Never read a property of a
// script's value: it may run a getter or a trap. Use descriptors and the functions below.
(global, host, { hooks, scriptName, showUndefined }) => {
  const MAX_DEPTH = 6;
  const MAX_ENTRIES = 100;
  const MAX_NODES = 5_000;
  const MAX_STRING = 10_000;
  const MAX_ROWS = 1_000;
  const MAX_REQUESTS = 6;

  const { apply, defineProperty, getOwnPropertyDescriptor, getPrototypeOf } = Reflect;
  const { hasOwn, keys } = Object;

  // The script can replace its own globals, so keep the original constructors.
  const realm = {};
  for (const name of Object.getOwnPropertyNames(global)) realm[name] = global[name];

  const getter = (prototype, key) => {
    const { get } = getOwnPropertyDescriptor(prototype, key);
    return (value) => apply(get, value, []);
  };
  const method =
    (f) =>
    (value, ...args) =>
      apply(f, value, args);

  const stackOf = getter(Error.prototype, "stack");
  const sourceOf = method(Function.prototype.toString);
  const timeOf = method(Date.prototype.getTime);
  const mapSize = getter(Map.prototype, "size");
  const mapEntries = method(Map.prototype.entries);
  const setSize = getter(Set.prototype, "size");
  const setValues = method(Set.prototype.values);
  const typedArray = getPrototypeOf(Uint8Array.prototype);
  const view = {
    buffer: getter(typedArray, "buffer"),
    byteOffset: getter(typedArray, "byteOffset"),
    byteLength: getter(typedArray, "byteLength"),
    length: getter(typedArray, "length"),
  };
  const dataView = {
    buffer: getter(DataView.prototype, "buffer"),
    byteOffset: getter(DataView.prototype, "byteOffset"),
    byteLength: getter(DataView.prototype, "byteLength"),
  };
  const domException = {
    name: getter(DOMException.prototype, "name"),
    message: getter(DOMException.prototype, "message"),
  };
  const regExpSource = getter(RegExp.prototype, "source");
  const regExpFlags = [
    ["d", "hasIndices"],
    ["g", "global"],
    ["i", "ignoreCase"],
    ["m", "multiline"],
    ["s", "dotAll"],
    ["u", "unicode"],
    ["v", "unicodeSets"],
    ["y", "sticky"],
  ].map(([flag, key]) => [flag, getter(RegExp.prototype, key)]);
  const regExpFlagsOf = (value) =>
    regExpFlags.map(([flag, isSet]) => (isSet(value) ? flag : "")).join("");
  const bytesOf = (value, kind) => {
    try {
      return kind === "DataView"
        ? new Uint8Array(dataView.buffer(value), dataView.byteOffset(value), dataView.byteLength(value))
        : new Uint8Array(value);
    } catch {
      // The buffer was detached, or shrunk below the view.
      return [];
    }
  };
  const primitives = {
    Number: method(Number.prototype.valueOf),
    String: method(String.prototype.valueOf),
    Boolean: method(Boolean.prototype.valueOf),
    Symbol: method(Symbol.prototype.valueOf),
    BigInt: method(BigInt.prototype.valueOf),
  };

  const isObject = (value) =>
    typeof value === "function" || (typeof value === "object" && value !== null);
  const isProxy = (value) => host.className(value) === "Proxy";

  /** The value a property has without running a getter or a proxy trap. */
  const lookup = (value, key) => {
    for (let owner = value; owner !== null && !isProxy(owner); owner = getPrototypeOf(owner)) {
      const property = getOwnPropertyDescriptor(owner, key);
      if (property) return property.value;
    }
  };

  const ownName = (f) => {
    const name = getOwnPropertyDescriptor(f, "name")?.value;
    return typeof name === "string" ? name : "";
  };

  const constructorName = (value) => {
    for (
      let prototype = getPrototypeOf(value);
      prototype !== null && !isProxy(prototype);
      prototype = getPrototypeOf(prototype)
    ) {
      const constructor = getOwnPropertyDescriptor(prototype, "constructor")?.value;
      const name = typeof constructor === "function" && !isProxy(constructor) && ownName(constructor);
      if (name) return name;
    }
  };

  const clip = (text) =>
    text.length > MAX_STRING
      ? `${text.slice(0, MAX_STRING)}… ${text.length - MAX_STRING} more characters`
      : text;

  const functionText = (f) => {
    const name = ownName(f);
    if (/^class\b/.test(sourceOf(f))) {
      const parent = getPrototypeOf(f);
      const parentName = typeof parent === "function" && !isProxy(parent) && ownName(parent);
      return `[class ${name || "(anonymous)"}${parentName ? ` extends ${parentName}` : ""}]`;
    }
    return `[${host.className(f)}${name ? `: ${name}` : " (anonymous)"}]`;
  };

  // The engine writes "    at name (file:line:column)", or "    at file:line:column" for a
  // syntax error.
  const position = `${RegExp.escape(scriptName)}:(\\d{1,9}):(\\d{1,9})`;
  const frame = new RegExp(`^ {4}at (?:(.*) \\()?${position}\\)?$`, "m");
  const everyFrame = new RegExp(frame, "gm");
  const lineOf = ([, , line, column]) => host.sourceLine(Number(line), Number(column));
  const framesOf = (stack) =>
    typeof stack === "string"
      ? Array.from(stack.matchAll(everyFrame), (match) => ({
          function: match[1] === undefined || match[1] === "<eval>" ? "<script>" : clip(match[1]),
          line: lineOf(match),
        })).filter(({ line }) => line !== undefined)
      : [];

  /** The line to blame when no user code is on the stack, as in `setTimeout(console.log)`. */
  let origin;

  const callerLine = () => {
    const match = frame.exec(new Error().stack);
    return match ? lineOf(match) : origin;
  };

  const atom = (kind, text) => ({ atom: [kind, clip(text)] });
  const note = (text) => atom("note", text);
  const at = (value) => ({ key: "position", value });

  const inspector = (maxDepth = MAX_DEPTH) => {
    const ancestors = new Set();
    let nodes = MAX_NODES;

    const inspect = (value) => {
      nodes -= 1;
      switch (typeof value) {
        case "string":
          return { string: clip(value) };
        case "undefined":
          return atom("nullish", "undefined");
        case "boolean":
          return atom("bool", String(value));
        case "number":
          return atom("number", Object.is(value, -0) ? "-0" : String(value));
        case "bigint":
          return atom("number", `${value}n`);
        case "symbol":
          return atom("symbol", String(value));
      }
      if (value === null) return atom("nullish", "null");
      if (ancestors.has(value)) return note("[Circular]");
      ancestors.add(value);
      const shown = inspectObject(value, host.className(value));
      ancestors.delete(value);
      return shown;
    };

    const inspectObject = (value, kind) => {
      switch (kind) {
        case "Proxy":
          return inspectProxy(value);
        case "Error":
        case "DOMException":
          return { error: exception(value, kind) };
        case "Date": {
          const time = timeOf(value);
          return atom("date", Number.isNaN(time) ? "Invalid Date" : new Date(time).toISOString());
        }
        case "RegExp":
          return atom("regExp", `/${regExpSource(value)}/${regExpFlagsOf(value)}`);
        case "Number":
        case "String":
        case "Boolean":
        case "Symbol":
        case "BigInt": {
          const { string, atom: primitive } = inspect(primitives[kind](value));
          return primitive
            ? atom(primitive[0], `[${kind}: ${primitive[1]}]`)
            : note(`[String: ${JSON.stringify(string)}]`);
        }
      }
      if (typeof value === "function") {
        const text = functionText(value);
        const names = ownKeys(value);
        return names.length > 0
          ? object(text, "record", () => named(value, names))
          : atom("function", text);
      }

      const name = constructorName(value);
      switch (kind) {
        case "Array": {
          const { length } = value;
          const label = name === "Array" ? undefined : `${name ?? "Array"}(${length})`;
          return object(label, "list", () => elements(value, length));
        }
        case "Arguments":
          return object(kind, "list", () => elements(value, keys(value).length));
        case "Map": {
          const entries = mapEntries(value);
          const next = () => {
            const [key, item] = entries.next().value;
            return { key: { value: inspect(key) }, value: inspect(item) };
          };
          const size = mapSize(value);
          return object(`${name ?? kind}(${size})`, "record", () => collect(size, next));
        }
        case "Set": {
          const values = setValues(value);
          const size = setSize(value);
          return object(`${name ?? kind}(${size})`, "record", () =>
            collect(size, () => at(inspect(values.next().value))),
          );
        }
        case "ArrayBuffer":
        case "SharedArrayBuffer":
        case "DataView": {
          const bytes = bytesOf(value, kind);
          const { length } = bytes;
          return object(`${name ?? kind}(${length})`, "list", () => numbers(bytes, length));
        }
        case "Promise": {
          const [state, result] = host.promise(value);
          return object(name ?? kind, "record", () => {
            const properties = state === "fulfilled" ? [] : [at(note(`<${state}>`))];
            if (state !== "pending") properties.push(at(inspect(result)));
            return { properties, omitted: 0 };
          });
        }
      }
      if (kind.endsWith("Array")) {
        const length = view.length(value);
        return object(`${name ?? kind}(${length})`, "list", () => numbers(value, length));
      }
      const shown = headersFields(value) ?? responseFields(value) ?? value;
      return object(plainLabel(value, name), "record", () => named(shown, ownKeys(shown)));
    };

    const inspectProxy = (proxy) => {
      const target = host.proxyTarget(proxy);
      if (target === null) return note("[Revoked Proxy]");
      const shown = inspect(target);
      if (shown.object) {
        const { label } = shown.object;
        shown.object.label = label === undefined ? "Proxy" : `Proxy(${label})`;
      } else if (shown.atom) {
        shown.atom[1] = `Proxy(${shown.atom[1]})`;
      }
      return shown;
    };

    const object = (label, shape, contents) => {
      if (ancestors.size > maxDepth) return note(`[${label ?? (shape === "list" ? "Array" : "Object")}]`);
      return { object: { label: label && clip(label), shape, ...contents() } };
    };

    const plainLabel = (value, name) => {
      if (name !== undefined && name !== "Object") return name;
      const tag = lookup(value, Symbol.toStringTag);
      if (typeof tag === "string") return tag;
      return name === undefined ? "[Object: null prototype]" : undefined;
    };

    const ownKeys = (value) => {
      const symbols = Object.getOwnPropertySymbols(value).filter(
        (symbol) => getOwnPropertyDescriptor(value, symbol).enumerable,
      );
      return [...keys(value), ...symbols];
    };

    const collect = (count, next) => {
      const properties = [];
      while (properties.length < Math.min(count, MAX_ENTRIES) && nodes > 0) properties.push(next());
      return { properties, omitted: count - properties.length };
    };

    const property = (value, key) => {
      const { get, set, value: held } = getOwnPropertyDescriptor(value, key);
      if (get) return note(set ? "[Getter/Setter]" : "[Getter]");
      return set ? note("[Setter]") : inspect(held);
    };

    const named = (value, names) => {
      let index = 0;
      return collect(names.length, () => {
        const key = names[index++];
        const shown = typeof key === "symbol" ? { symbol: clip(String(key)) } : { name: clip(key) };
        return { key: shown, value: property(value, key) };
      });
    };

    const numbers = (array, length) => {
      let index = 0;
      return collect(length, () => at(inspect(array[index++])));
    };

    const elements = (array, length) => {
      // Listing the keys of a huge array would take more memory than the array.
      const isSmall = length <= MAX_NODES;
      const properties = [];
      let index = 0;
      while (index < length && properties.length < MAX_ENTRIES && nodes > 0) {
        const start = index;
        while (index < length && nodes > 0 && !hasOwn(array, index)) {
          index += 1;
          nodes -= 1;
        }
        const holes = index - start;
        if (holes > 0) properties.push(at(note(`<${holes} empty item${holes > 1 ? "s" : ""}>`)));
        else properties.push(at(property(array, index++)));
      }
      const extra = isSmall ? ownKeys(array).filter((key) => !(Number(key) < length)) : [];
      const { properties: rest, omitted } = named(array, extra);
      return { properties: [...properties, ...rest], omitted: length - index + omitted };
    };

    const exception = (error, kind) => {
      const isDom = kind === "DOMException";
      const name = isDom ? domException.name(error) : lookup(error, "name");
      const message = isDom ? domException.message(error) : lookup(error, "message");
      const names = ownKeys(error).filter((key) => !["name", "message", "stack"].includes(key));
      for (const key of ["cause", "errors"]) {
        if (hasOwn(error, key) && !names.includes(key)) names.push(key);
      }
      const isDeep = ancestors.size > maxDepth;
      return {
        name: clip((name !== "Error" && nameText(name)) || constructorName(error) || "Error"),
        message: typeof message === "string" ? clip(message) : "",
        stack: framesOf(isDom ? lookup(error, "stack") : stackOf(error)),
        properties: isDeep ? [] : named(error, names).properties,
      };
    };

    return inspect;
  };

  const nameText = (name) => (typeof name === "string" ? name : "");
  const inspect = (value) => inspector()(value);
  const text = (value) => (typeof value === "string" ? value : host.show(encode(inspect(value))));

  const encode = (value) =>
    JSON.stringify(value, (_, item) => (typeof item === "string" ? item.toWellFormed() : item));

  let depth = 0;
  const emit = (level, body, line = callerLine()) => host.emit(encode({ line, level, depth, body }));

  /** The operand of the latest `throw`. Tells the line of a thrown value that has no stack. */
  let thrown;

  const uncaught = (reason, line = origin) => {
    const shown = inspect(reason);
    const threw = thrown && Object.is(thrown.value, reason) ? thrown.line : line;
    emit("error", { uncaught: shown }, shown.error?.stack[0]?.line ?? threw);
  };

  /** For synchronous errors. The engine throws `null` when it cannot even allocate the error. */
  const threw = (reason, line) => {
    const isOutOfMemory = reason === null && thrown?.value !== null;
    uncaught(isOutOfMemory ? new InternalError("out of memory") : reason, line);
  };

  const number = (value, parse) => {
    if (typeof value === "bigint") return `${value}n`;
    return String(isObject(value) || typeof value === "symbol" ? NaN : parse(value));
  };

  const json = (value) => {
    try {
      return String(JSON.stringify(value));
    } catch (error) {
      return text(error);
    }
  };

  const formatters = {
    s: text,
    o: text,
    O: text,
    d: (value) => number(value, Number),
    i: (value) => number(value, parseInt),
    f: (value) => number(value, parseFloat),
    j: json,
    c: () => "",
  };

  const format = (args) => {
    if (args.length < 2 || typeof args[0] !== "string") return args.map(inspector());
    let used = 1;
    const formatted = args[0].replace(/%([sdifoOjc%])/g, (specifier, letter) => {
      if (letter === "%") return "%";
      return used < args.length ? formatters[letter](args[used++]) : specifier;
    });
    return [formatted, ...args.slice(used)].map(inspector());
  };

  const print = (level, args) => emit(level, { values: format(args) });

  const unwrap = (value) => {
    while (isObject(value) && isProxy(value)) value = host.proxyTarget(value);
    return value;
  };

  /** Each row is its label and its cells. */
  const tableRows = (data) => {
    switch (host.className(data)) {
      case "Map": {
        const row = ([key, value], index) => [index, [["Key", key], ...cells(value)]];
        return { count: mapSize(data), rows: mapEntries(data).map(row) };
      }
      case "Set": {
        const row = (value, index) => [index, cells(value)];
        return { count: setSize(data), rows: setValues(data).map(row) };
      }
      default: {
        const names = keys(data);
        const row = (key) => [key, cells(getOwnPropertyDescriptor(data, key).value)];
        return { count: names.length, rows: names.values().map(row) };
      }
    }
  };

  /** Column name and value of each cell. */
  const cells = (value) => {
    const row = unwrap(value);
    if (typeof row !== "object" || row === null) return [["Value", row]];
    return keys(row)
      .slice(0, MAX_ENTRIES)
      .map((key) => [key, getOwnPropertyDescriptor(row, key).value]);
  };

  const table = (data, only) => {
    const inspectCell = inspector(1);
    const { count, rows: everyRow } = tableRows(data);
    const rows = [...everyRow.take(MAX_ROWS)];
    const columns = new Set(rows.flatMap(([, row]) => row.map(([column]) => column)));
    // "Value" holds the rows that are not objects. It goes last.
    if (columns.delete("Value")) columns.add("Value");
    const shown = Array.isArray(only)
      ? keys(only).map((key) => String(getOwnPropertyDescriptor(only, key).value))
      : [...columns].slice(0, MAX_ENTRIES);
    const inspected = rows.map(([label, row]) => {
      const values = new Map(row);
      return [
        { string: clip(String(label)) },
        ...shown.map((column) => (values.has(column) ? inspectCell(values.get(column)) : null)),
      ];
    });
    if (count > rows.length) {
      inspected.push([note(`… ${count - rows.length} more`), ...shown.map(() => null)]);
    }
    return { columns: ["(index)", ...shown].map(clip), rows: inspected };
  };

  const counts = new Map();
  const timings = new Map();
  const elapsed = (label) => `${label}: ${(performance.now() - timings.get(label)).toFixed(3)}ms`;
  const missing = (what, label) => print("warn", [`${what} "${label}" does not exist`]);

  const console = {
    log(...args) {
      print("log", args);
    },
    info(...args) {
      print("info", args);
    },
    debug(...args) {
      print("log", args);
    },
    warn(...args) {
      print("warn", args);
    },
    error(...args) {
      print("error", args);
    },
    dir(value) {
      emit("log", { values: [inspect(value)] });
    },
    table(data, columns) {
      const target = unwrap(data);
      if (typeof target === "object" && target !== null) emit("log", { table: table(target, columns) });
      else print("log", [data]);
    },
    group(...args) {
      if (args.length > 0) print("log", args);
      depth += 1;
    },
    groupCollapsed(...args) {
      if (args.length > 0) print("log", args);
      depth += 1;
    },
    groupEnd() {
      depth = Math.max(0, depth - 1);
    },
    count(name = "default") {
      const label = text(name);
      const count = (counts.get(label) ?? 0) + 1;
      counts.set(label, count);
      print("log", [`${label}: ${count}`]);
    },
    countReset(name = "default") {
      const label = text(name);
      if (!counts.delete(label)) missing("Counter", label);
    },
    time(name = "default") {
      const label = text(name);
      if (timings.has(label)) print("warn", [`Timer "${label}" already exists`]);
      else timings.set(label, performance.now());
    },
    timeLog(name = "default", ...args) {
      const label = text(name);
      if (timings.has(label)) emit("log", { values: [elapsed(label), ...args].map(inspector()) });
      else missing("Timer", label);
    },
    timeEnd(name = "default") {
      const label = text(name);
      if (!timings.has(label)) return missing("Timer", label);
      print("log", [elapsed(label)]);
      timings.delete(label);
    },
    assert(condition, ...args) {
      if (condition) return;
      const message = typeof args[0] === "string" ? `Assertion failed: ${args.shift()}` : "Assertion failed";
      print("error", [message, ...args]);
    },
    trace(...args) {
      const message = format(args).map((value) => host.show(encode(value))).join(" ");
      const stack = framesOf(new Error().stack);
      emit("log", { values: [{ error: { name: "Trace", message, stack, properties: [] } }] });
    },
    clear() {
      depth = 0;
      host.clear();
    },
  };

  /** Sorted by due time, then by creation. */
  const timers = [];
  let lastTimer = 0;

  const enqueue = (timer) => {
    const before = timers.findLastIndex(({ due }) => due <= timer.due);
    timers.splice(before + 1, 0, timer);
  };

  const schedule = (callback, delay, repeats, args) => {
    if (typeof callback !== "function") {
      throw new realm.TypeError(`A timer needs a function, got ${text(callback)}`);
    }
    lastTimer += 1;
    const interval = repeats ? delay : undefined;
    const due = performance.now() + delay;
    enqueue({ id: lastTimer, callback, args, due, interval, line: callerLine() });
    return lastTimer;
  };

  // Like browsers and Node: out of range counts as the shortest delay.
  const clampDelay = (delay) => (delay >= 1 && delay < 2 ** 31 ? Math.trunc(delay) : 1);

  const cancel = (id) => {
    const index = timers.findIndex((timer) => timer.id === id);
    if (index >= 0) timers.splice(index, 1);
  };

  const cloneFailure = (value) =>
    new realm.DOMException(`${text(value)} could not be cloned`, "DataCloneError");

  const cloner = () => {
    const copies = new Map();

    const clone = (value) => {
      if (typeof value === "symbol") throw cloneFailure(value);
      if (!isObject(value)) return value;
      if (copies.has(value)) return copies.get(value);
      const [copy, fill] = shell(value, host.className(value));
      copies.set(value, copy);
      fill?.();
      return copy;
    };

    /** An empty copy, and a function that fills it once cycles can refer to it. */
    const shell = (value, kind) => {
      const properties = (copy) => [copy, () => cloneProperties(value, keys(value), copy)];
      switch (kind) {
        case "Object":
        case "Arguments":
          return properties(new realm.Object());
        case "Array":
          return properties(new realm.Array(value.length));
        case "Number":
        case "String":
        case "Boolean":
        case "BigInt":
          return [realm.Object(primitives[kind](value))];
        case "Date":
          return [new realm.Date(timeOf(value))];
        case "RegExp":
          return [new realm.RegExp(regExpSource(value), regExpFlagsOf(value))];
        case "Map": {
          const copy = new realm.Map();
          const entries = [...mapEntries(value)];
          const set = method(Map.prototype.set);
          return [copy, () => entries.forEach(([key, item]) => set(copy, clone(key), clone(item)))];
        }
        case "Set": {
          const copy = new realm.Set();
          const values = [...setValues(value)];
          const add = method(Set.prototype.add);
          return [copy, () => values.forEach((item) => add(copy, clone(item)))];
        }
        case "Error":
          return cloneError(value);
        case "ArrayBuffer": {
          const bytes = bytesOf(value, kind);
          const copy = new realm.ArrayBuffer(bytes.length);
          new Uint8Array(copy).set(bytes);
          return [copy];
        }
        case "DataView": {
          const buffer = clone(dataView.buffer(value));
          return [new realm.DataView(buffer, dataView.byteOffset(value), dataView.byteLength(value))];
        }
      }
      if (typeof value !== "function" && kind.endsWith("Array")) {
        return [new realm[kind](clone(view.buffer(value)), view.byteOffset(value), view.length(value))];
      }
      throw cloneFailure(value);
    };

    const cloneProperties = (value, names, copy) => {
      for (const name of names) {
        const property = { value: clone(value[name]), writable: true, configurable: true };
        defineProperty(copy, name, { ...property, enumerable: getOwnPropertyDescriptor(value, name).enumerable });
      }
    };

    const cloneError = (error) => {
      const known = ["EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError"];
      const name = known.find((name) => name === lookup(error, "name")) ?? "Error";
      const copy = new realm[name]();
      const names = ["message", "cause"].filter((key) => hasOwn(error, key));
      return [copy, () => cloneProperties(error, names, copy)];
    };

    return clone;
  };

  const parseJson = realm.JSON.parse;

  // Set by the classes below, which alone can see the private parts. The first two return what the
  // console shows, or `undefined` for any other object.
  let headersFields;
  let responseFields;
  let receivedResponse;

  /** Names are in lower case. Several values of one name are kept apart for `getSetCookie`. */
  class Headers {
    #values = new Map();

    constructor(init) {
      if (init === undefined || init === null) return;
      if (!isObject(init)) throw new realm.TypeError("Headers need an object or a list of pairs");
      const pairs = init[Symbol.iterator] ? init : keys(init).map((name) => [name, init[name]]);
      for (const [name, value] of pairs) this.append(name, value);
    }

    static #name(name) {
      const text = String(name).toLowerCase();
      if (/^[\w!#$%&'*+.^`|~-]+$/.test(text)) return text;
      throw new realm.TypeError(`${JSON.stringify(text)} is not a valid header name`);
    }

    static #value(value) {
      const text = String(value).trim();
      if (!/[\0\r\n]/.test(text)) return text;
      throw new realm.TypeError(`${JSON.stringify(text)} is not a valid header value`);
    }

    static {
      headersFields = (value) => (#values in value ? Object.fromEntries(value.#pairs()) : undefined);
    }

    #pairs() {
      const names = [...this.#values.keys()].sort();
      return names.map((name) => realm.Array.of(name, this.get(name)));
    }

    append(name, value) {
      const key = Headers.#name(name);
      this.#values.set(key, [...(this.#values.get(key) ?? []), Headers.#value(value)]);
    }
    set(name, value) {
      this.#values.set(Headers.#name(name), [Headers.#value(value)]);
    }
    get(name) {
      return this.#values.get(Headers.#name(name))?.join(", ") ?? null;
    }
    has(name) {
      return this.#values.has(Headers.#name(name));
    }
    delete(name) {
      this.#values.delete(Headers.#name(name));
    }
    getSetCookie() {
      return realm.Array.of(...(this.#values.get("set-cookie") ?? []));
    }
    forEach(callback, self) {
      for (const [name, value] of this.#pairs()) apply(callback, self, [value, name, this]);
    }
    entries() {
      return this.#pairs().values();
    }
    keys() {
      return this.#pairs().map(([name]) => name).values();
    }
    values() {
      return this.#pairs().map(([, value]) => value).values();
    }
    [Symbol.iterator]() {
      return this.entries();
    }
  }

  /** The bytes to send, and the content type when the body implies one. */
  const encodeBody = (body) => {
    if (body === undefined || body === null) return {};
    const kind = isObject(body) ? host.className(body) : "String";
    if (kind === "ArrayBuffer" || kind === "DataView") return { bytes: bytesOf(body, kind).slice() };
    if (kind !== "Array" && kind.endsWith("Array")) {
      const bytes = new Uint8Array(view.buffer(body), view.byteOffset(body), view.byteLength(body));
      return { bytes: bytes.slice() };
    }
    return { bytes: host.utf8(String(body).toWellFormed()), type: "text/plain;charset=UTF-8" };
  };

  class Response {
    #bytes;
    #head;
    #isUsed = false;

    constructor(body, { status = 200, statusText = "", headers } = {}) {
      const { bytes, type } = encodeBody(body);
      this.#bytes = bytes;
      this.#head = { url: "", redirected: false, status, statusText, headers: new Headers(headers) };
      if (type && !this.headers.has("content-type")) this.headers.set("content-type", type);
    }

    static {
      receivedResponse = (head, bytes) => {
        const response = new Response();
        response.#bytes = bytes;
        response.#head = { ...head, headers: new Headers(head.headers) };
        return response;
      };
      responseFields = (value) => {
        if (!(#head in value)) return;
        const { status, statusText, url, redirected, headers } = value.#head;
        const ok = status >= 200 && status < 300;
        return { status, statusText, ok, url, redirected, headers, bodyUsed: value.#isUsed };
      };
    }

    get status() {
      return this.#head.status;
    }
    get statusText() {
      return this.#head.statusText;
    }
    get ok() {
      return this.status >= 200 && this.status < 300;
    }
    get url() {
      return this.#head.url;
    }
    get redirected() {
      return this.#head.redirected;
    }
    get headers() {
      return this.#head.headers;
    }
    get bodyUsed() {
      return this.#isUsed;
    }

    #read(convert) {
      return new realm.Promise((resolve) => {
        if (this.#isUsed) throw new realm.TypeError("The body of this response was already read");
        this.#isUsed = this.#bytes !== undefined;
        resolve(convert(this.#bytes ?? new Uint8Array()));
      });
    }
    text() {
      return this.#read(host.text);
    }
    json() {
      return this.#read((bytes) => parseJson(host.text(bytes)));
    }
    bytes() {
      return this.#read((bytes) => new realm.Uint8Array(bytes));
    }
    arrayBuffer() {
      return this.#read((bytes) => new realm.Uint8Array(bytes).buffer);
    }
    clone() {
      if (this.#isUsed) throw new realm.TypeError("The body of this response was already read");
      return receivedResponse(this.#head, this.#bytes);
    }
  }

  const METHODS = ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"];
  const REDIRECTS = ["follow", "manual", "error"];

  const describeRequest = (url, init) => {
    const { method = "GET", headers: given, body, redirect = "follow" } = init ?? {};
    const upper = String(method).toUpperCase();
    const name = METHODS.includes(upper) ? upper : String(method);
    const headers = new Headers(given);
    const { bytes, type } = encodeBody(body);
    if (bytes && (name === "GET" || name === "HEAD")) {
      throw new realm.TypeError(`A ${name} request cannot have a body`);
    }
    if (!REDIRECTS.includes(redirect)) {
      throw new realm.TypeError(`redirect has to be one of ${REDIRECTS.join(", ")}`);
    }
    if (type && !headers.has("content-type")) headers.set("content-type", type);
    const head = encode({ url: String(url), method: name, headers: [...headers], redirect });
    return { head, bytes };
  };

  /** Requests that wait until fewer than `MAX_REQUESTS` are under way. */
  const queued = [];
  /** The ones under way, by number. */
  const requests = new Map();
  let lastRequest = 0;

  const sendRequests = () => {
    while (queued.length > 0 && requests.size < MAX_REQUESTS) {
      const request = queued.shift();
      lastRequest += 1;
      requests.set(lastRequest, request);
      host.fetch(lastRequest, request.head, request.bytes);
    }
  };

  const finishRequest = (id) => {
    const request = requests.get(id);
    requests.delete(id);
    origin = request.line;
    sendRequests();
    return request;
  };

  const globals = {
    console,
    Headers,
    Response,
    fetch(url, init) {
      const line = callerLine();
      // Made now, because later the stack no longer leads to the line that asked.
      const failure = new realm.TypeError("fetch failed");
      return new realm.Promise((resolve, reject) => {
        queued.push({ ...describeRequest(url, init), line, failure, resolve, reject });
        sendRequests();
      });
    },
    structuredClone(value) {
      return cloner()(value);
    },
    setTimeout(callback, delay, ...args) {
      return schedule(callback, clampDelay(delay), false, args);
    },
    setInterval(callback, delay, ...args) {
      return schedule(callback, clampDelay(delay), true, args);
    },
    setImmediate(callback, ...args) {
      return schedule(callback, 0, false, args);
    },
    clearTimeout: cancel,
    clearInterval: cancel,
    clearImmediate: cancel,
  };
  for (const [name, value] of Object.entries(globals)) {
    defineProperty(global, name, { value, writable: true, configurable: true });
  }

  const hook = {
    result(line, value) {
      if (value !== undefined || showUndefined) emit("result", { values: [inspect(value)] }, line);
    },
    thrown(line, value) {
      thrown = { line, value };
      return value;
    },
  };
  defineProperty(global, hooks, { value: hook });

  // `promise.then(console.log)` runs with no user code on the stack, so note the line up front.
  const consoleMethods = new Set(Object.values(console));
  const located = (callback) => {
    if (!consoleMethods.has(callback)) return callback;
    const line = callerLine();
    return (value) => {
      const outer = origin;
      origin = line;
      try {
        callback(value);
      } finally {
        origin = outer;
      }
    };
  };
  const nativeThen = method(realm.Promise.prototype.then);
  const { then } = {
    then(onFulfilled, onRejected) {
      return nativeThen(this, located(onFulfilled), located(onRejected));
    },
  };
  defineProperty(realm.Promise.prototype, "then", { value: then, writable: true, configurable: true });

  /** Rejected promises nobody handled yet. */
  const rejections = new Map();

  return {
    threw,
    isFetching: () => requests.size > 0,
    responded(id, head, body) {
      finishRequest(id).resolve(receivedResponse(JSON.parse(head), new Uint8Array(body)));
    },
    fetchFailed(id, reason) {
      const { failure, reject } = finishRequest(id);
      const message = `fetch failed: ${reason}`;
      defineProperty(failure, "message", { value: message, writable: true, configurable: true });
      reject(failure);
    },
    rejected(promise, reason, isHandled) {
      if (!isHandled) {
        rejections.set(promise, { line: callerLine(), value: reason });
        return;
      }
      // `await` is about to throw the reason again.
      thrown = rejections.get(promise) ?? thrown;
      rejections.delete(promise);
    },
    /** Takes the script's own promise, once it has run up to its first `await`. */
    scriptStarted(promise) {
      const rejection = rejections.get(promise);
      rejections.delete(promise);
      if (rejection) threw(rejection.value, rejection.line);
    },
    reportRejections() {
      for (const { line, value } of rejections.values()) uncaught(value, line);
      rejections.clear();
    },
    /** Milliseconds until the next timer is due. */
    nextTimer: () => (timers.length > 0 ? Math.max(0, timers[0].due - performance.now()) : undefined),
    runTimer() {
      const timer = timers.shift();
      const { callback, args, interval, line } = timer;
      if (interval !== undefined) enqueue({ ...timer, due: performance.now() + interval });
      origin = line;
      apply(callback, undefined, args);
    },
  };
};
