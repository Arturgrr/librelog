// The whole host API of a dictation script: `console`, and `fetch`, which the
// native side refuses unless the person allowed this exact script to use it.
(() => {
  const { log, request } = globalThis.__host;
  delete globalThis.__host;
  const format = (values) =>
    values
      .map((value) => {
        if (typeof value === "string") return value;
        if (value instanceof Error) return String(value);
        try {
          return JSON.stringify(value) ?? String(value);
        } catch {
          return String(value);
        }
      })
      .join(" ");
  const write = (...values) => log(format(values));
  globalThis.console = Object.freeze({
    log: write,
    info: write,
    debug: write,
    warn: write,
    error: write,
  });

  const waiting = new Map();
  globalThis.fetch = (url, init = {}) =>
    new Promise((resolve, reject) => {
      const body = init.body;
      if (body != null && typeof body !== "string")
        throw new TypeError("fetch: the body must be a string");
      const id = request(
        JSON.stringify({
          url: String(url),
          method: String(init.method ?? "GET").toUpperCase(),
          headers: Object.entries(init.headers ?? {}).map(([name, value]) => [
            name,
            String(value),
          ]),
          body: body ?? null,
        }),
      );
      waiting.set(id, { resolve, reject });
    });

  return (id, error, answer) => {
    const { resolve, reject } = waiting.get(id);
    waiting.delete(id);
    if (error != null) return reject(new TypeError(`fetch: ${error}`));
    const { status, headers, body } = JSON.parse(answer);
    const named = new Map(headers);
    resolve(
      Object.freeze({
        status,
        ok: status >= 200 && status < 300,
        headers: Object.freeze({
          get: (name) => named.get(String(name).toLowerCase()) ?? null,
          has: (name) => named.has(String(name).toLowerCase()),
        }),
        text: async () => body,
        json: async () => JSON.parse(body),
      }),
    );
  };
})();
