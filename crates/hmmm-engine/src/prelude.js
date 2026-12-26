// Evaluated by the engine in each fresh environment, after the game has loaded.
// It turns JSON into arguments, calls one game function and turns the result
// back into JSON, refusing anything that JSON would silently change.
(() => {
  const freeze = value => {
    if (value !== null && typeof value === "object") {
      Object.values(value).forEach(freeze);
      Object.freeze(value);
    }
    return value;
  };

  const fail = (path, what) => {
    throw new TypeError(`${path} is ${what}, which can't be stored. ` +
      "Use only plain objects, arrays, strings, finite numbers, true, false and null.");
  };

  const check = (value, path, parents) => {
    if (value === null || typeof value === "string" || typeof value === "boolean") return;
    if (typeof value === "number") {
      if (!Number.isFinite(value)) fail(path, String(value));
      return;
    }
    if (typeof value !== "object") fail(path, value === undefined ? "undefined" : `a ${typeof value}`);
    if (parents.includes(value)) fail(path, "a loop back to an object that contains it");
    const inside = [...parents, value];
    if (Array.isArray(value)) {
      for (let i = 0; i < value.length; i++) check(value[i], `${path}[${i}]`, inside);
      return;
    }
    const proto = Object.getPrototypeOf(value);
    if (proto !== Object.prototype && proto !== null)
      fail(path, `a ${proto.constructor?.name || "custom object"}`);
    for (const [key, item] of Object.entries(value))
      // A property set to undefined reads the same once it is gone.
      if (item !== undefined) check(item, `${path}.${key}`, inside);
  };

  return (target, name, args, frozen) => {
    const values = JSON.parse(args);
    if (frozen) freeze(values);
    const result = target(...values);
    check(result, `the result of ${name}`, []);
    return JSON.stringify(result);
  };
})()
