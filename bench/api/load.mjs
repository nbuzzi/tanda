// The clients: connections that stay open, each asking again as soon as it has its answer. They run in a few threads, because one
// thread cannot ask as fast as several processes of a server answer.
import { connect } from "node:net";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";

/** The bytes of one request */
export function bytes(port, { method, path, body }) {
  const text = body === undefined ? "" : typeof body === "string" ? body : JSON.stringify(body);
  const about = body === undefined ? "" : `Content-Type: application/json\r\nContent-Length: ${Buffer.byteLength(text)}\r\n`;
  return Buffer.from(`${method} ${path} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\n${about}\r\n${text}`);
}

/** Asks on so many connections until the time is over. `status` is what every answer has to have. */
async function ask(port, requests, status, connections, first, seconds) {
  const sent = requests.map((r) => bytes(port, r));
  const times = [];
  const end = performance.now() + seconds * 1000;
  const one = (at) => new Promise((done, fail) => {
    const socket = connect({ port, host: "127.0.0.1", noDelay: true });
    let [got, size, start, finished] = [Buffer.alloc(0), -1, 0, false];
    const next = () => {
      if (performance.now() >= end) return (finished = true), socket.end(), done();
      [got, size, start] = [Buffer.alloc(0), -1, performance.now()];
      socket.write(sent[at++ % sent.length]);
    };
    socket.on("connect", next).on("error", fail).on("close", () => finished || fail(new Error("the server closed the connection")));
    socket.on("data", (chunk) => {
      got = got.length ? Buffer.concat([got, chunk]) : chunk;
      if (size < 0) {
        const at = got.indexOf("\r\n\r\n");
        if (at < 0) return;
        const head = got.toString("latin1", 0, at + 4);
        if (!head.startsWith(`HTTP/1.1 ${status} `)) return fail(new Error(head.slice(0, 200)));
        size = at + 4 + Number(/content-length: (\d+)/i.exec(head)[1]);
      }
      if (got.length >= size) {
        times.push(performance.now() - start);
        next();
      }
    });
  });
  await Promise.all(Array.from({ length: connections }, (_, i) => one(first + i)));
  return times;
}

/** `threads` threads that are kept between calls */
export function clients(threads) {
  const workers = Array.from({ length: threads }, () => new Worker(new URL(import.meta.url), { workerData: "client" }));
  return {
    async load(port, { requests, status }, connections, seconds) {
      const began = performance.now();
      const parts = await Promise.all(workers.map((worker, i) => new Promise((done, fail) => {
        const share = Math.floor(connections / threads) + (i < connections % threads ? 1 : 0);
        const listen = (answer) => (worker.off("error", fail), answer.error ? fail(new Error(answer.error)) : done(answer.times));
        worker.once("message", listen).once("error", fail);
        worker.postMessage({ port, requests, status, connections: share, first: i * share, seconds });
      })));
      const took = (performance.now() - began) / 1000;
      const times = Float64Array.from(parts.flatMap((p) => Array.from(p))).sort();
      return { per_second: times.length / took, count: times.length, times };
    },
    end: () => Promise.all(workers.map((w) => w.terminate())),
  };
}

if (!isMainThread && workerData === "client") {
  parentPort.on("message", ({ port, requests, status, connections, first, seconds }) => {
    ask(port, requests, status, connections, first, seconds).then(
      (times) => parentPort.postMessage({ times: Float64Array.from(times) }),
      (error) => parentPort.postMessage({ error: error.message }),
    );
  });
}
