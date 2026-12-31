// One process, or so many of node:cluster that share the port. Prints "listening http://127.0.0.1:PORT" when all of them listen.
const cluster = require("node:cluster");

module.exports = function start(listen) {
  const workers = Number(process.env.WORKERS ?? 1);
  const say = (port) => console.log(`listening http://127.0.0.1:${port}`);
  if (workers === 1) return void listen().then(say);
  if (cluster.isWorker) return void listen();
  let ready = 0;
  cluster.on("listening", (_, { port }) => ++ready === workers && say(port));
  cluster.on("exit", () => process.exit(1));
  for (let i = 0; i < workers; i++) cluster.fork();
};
