# How many requests does a small JSON API answer?

The same API in Tanda, in NestJS with its two adapters, Express and Fastify, and by hand with `node:http`, which is there to show what
Node.js can do at best.

`results.json` has the last measurement. `report.mjs` makes the tables below from it.

## Repeat it

Linux with Node.js 24 or newer, npm and Cargo. `npm ci` downloads NestJS, with the versions of `package-lock.json`.

```sh
cargo build --release -p tanda-cli
cd bench/api
npm ci
npm run build                  # NestJS with the compiler of TypeScript, into dist/
node run.mjs --check           # does everybody answer the same?
node run.mjs                   # measures for some 15 minutes, and writes results.json
node report.mjs                # as tables; with --readme, into this file
```

| Option of `run.mjs` | |
| :-- | :-- |
| `--tanda PATH` | another binary |
| `--only tanda,node` | a part of it |
| `--workers 1,4` | each server once with so many processes or workers |
| `--rounds 5`, `--warm 1.5`, `--seconds 3` | rounds, and for each case how long it is asked before it counts and while it counts |
| `--connections 64`, `--threads 4` | connections of the clients, and the threads that they run in |
| `--allow-busy` | measures although other programs use more than 10% of the processors, and marks the result |
| `--out FILE` | instead of `results.json` |

## The API

| Case | Request | What the server does |
| :-- | :-- | :-- |
| `one` | `GET /users/:id` | a number from the path, one of 1,000 users that it has in memory |
| `list` | `GET /products?limit=50` | a number from the query, 50 of 100 products |
| `create` | `POST /orders` | reads JSON, checks it against the rules, adds up 5 lines, answers 201 |
| `refused` | `POST /orders` | the same with a quantity above the limit, answers 422 |

Nothing is kept and there is no database: what is left is the work of the server itself. `data.mjs` makes the data and the requests.
Before anything is measured, every server is asked these and a list of requests at the edges of the rules (`same.mjs`), and has to
give the status and the JSON of the program for `node:http`. If one differs, nothing is measured.

## How it is measured

- **Rounds.** In each, every server with every number of workers is started anew, in random order, and gets the four cases, in random order.
- **A case** is asked for the warm-up and then for the time that counts, by clients on the same computer that ask again as soon as they are answered.
- **Processor µs per request** is what the processes of the server used, divided by the answers. On a computer that others use it swings less than requests per second.
- **Memory** is what the processes of the server hold after all cases, with what they share counted once (PSS).
- **Busy.** The share of the processors that neither the server nor the clients used is noted for each time that counts, without the kernel's work for the network, which is nearly all from the measurement itself.

## What is not equal

- **Workers are not the same thing.** Node.js runs so many processes with `node:cluster`, each with its own copy of the data, and a first process that hands out connections. Tanda runs `--workers`: one process whose one thread accepts and reads, and runs the handlers of up to so many requests at once, each thread writing the answer that it made. In 0.8.0, which the results below are of, the one thread wrote all answers too. With one worker each is one process, and Node.js also uses other processors to collect garbage.
- **Each framework does what it does by itself.** Express adds `X-Powered-By` and an `ETag` of each answer, which costs time, and Tanda adds two headers for safety. The table has the bytes of each answer.
- **NestJS logs nothing, and `ValidationPipe` stands on the body only,** so the two requests that read do not pay for it.
- **An address is checked with one pattern** in all of them. `@IsEmail()` of class-validator and `@email` of Tanda check more, and neither is used.
- **Errors are worded differently,** and of a refused request only the status has to agree. A value of the wrong type is 400 in Tanda and 422 in NestJS here. The table below has each.
- **The programs are not equally long or equally safe.** The one for `node:http` checks only what these rules ask.
- **Tanda is an interpreter.** Node.js compiles while it runs, so it needs the warm-up, and Tanda gets the same.
- **The clients share the computer with the server.** With several workers they can be what is slow.

## What the numbers do not show

- **A real application** waits for a database or another service, which takes longer than all of this.
- **What NestJS has and Tanda does not:** its modules and libraries.
- **Long runs,** large bodies, encryption, and connections that are new for each request.
- **Your machine.** One computer, one system.

## Results

<!-- results -->

**The computer was busy:** other programs used 3% of its processors while this was measured (middle value; 0% to 41%), 12% just before and 43% just after. Requests per second and times are worse than on a free computer, and small differences mean nothing.

2026-12-31, AMD EPYC Processor (with IBPB), 12 cores of a virtual machine, 47 GB, Ubuntu 26.04.1 LTS. Tanda 0.8.0 at ffd66f23, Node.js 26.15.1, NestJS 12.8.0, Express 5.3.0, Fastify 5.12.10, class-validator 0.15.1.
5 rounds, each with a new process for every row, 64 connections that stay open, 1.5 s of warm-up and 3 s that count. Each number is the middle one of the rounds.

### `one`: one user by the id in the path

| Server | Workers | Requests per second | Lowest to highest | p50 ms | p99 ms | Processor µs per request | Answer: headers + body, bytes |
| :-- | --: | --: | --: | --: | --: | --: | --: |
| Tanda | 1 | 22,660 | 19,380 to 26,450 | 1.97 | 15.7 | 43.4 | 191 + 97 |
| node:http by hand | 1 | 21,370 | 13,100 to 24,100 | 2.20 | 15.3 | 47.6 | 155 + 97 |
| NestJS, Fastify | 1 | 13,400 | 7,415 to 14,690 | 4.05 | 20.2 | 74.1 | 171 + 97 |
| NestJS, Express | 1 | 7,391 | 3,208 to 8,100 | 7.04 | 37.3 | 142 | 235 + 97 |
| node:http by hand | 4 | 48,490 | 38,830 to 71,710 | 0.514 | 13.8 | 63.1 | 155 + 97 |
| NestJS, Fastify | 4 | 32,540 | 15,270 to 50,870 | 0.993 | 17.6 | 108 | 171 + 97 |
| Tanda | 4 | 20,940 | 11,930 to 33,430 | 1.71 | 20.3 | 59.2 | 191 + 97 |
| NestJS, Express | 4 | 20,590 | 14,290 to 33,700 | 1.81 | 26.5 | 184 | 235 + 97 |

### `list`: 50 products, how many comes from the query

| Server | Workers | Requests per second | Lowest to highest | p50 ms | p99 ms | Processor µs per request | Answer: headers + body, bytes |
| :-- | --: | --: | --: | --: | --: | --: | --: |
| node:http by hand | 1 | 16,170 | 11,830 to 17,540 | 2.90 | 19.3 | 62.2 | 157 + 3013 |
| Tanda | 1 | 14,300 | 13,900 to 16,550 | 3.34 | 22.0 | 66.8 | 193 + 3013 |
| NestJS, Fastify | 1 | 10,680 | 8,364 to 11,360 | 4.90 | 23.6 | 99.1 | 173 + 3013 |
| NestJS, Express | 1 | 5,507 | 4,524 to 6,528 | 8.60 | 38.0 | 207 | 238 + 3013 |
| node:http by hand | 4 | 43,780 | 14,020 to 49,030 | 0.699 | 12.9 | 82.9 | 157 + 3013 |
| NestJS, Fastify | 4 | 35,340 | 9,163 to 48,590 | 1.08 | 14.6 | 111 | 173 + 3013 |
| Tanda | 4 | 22,370 | 13,800 to 26,270 | 1.99 | 15.5 | 77.5 | 193 + 3013 |
| NestJS, Express | 4 | 21,870 | 12,850 to 30,740 | 1.87 | 23.4 | 173 | 238 + 3013 |

### `create`: an order with 5 lines, checked and added up

| Server | Workers | Requests per second | Lowest to highest | p50 ms | p99 ms | Processor µs per request | Answer: headers + body, bytes |
| :-- | --: | --: | --: | --: | --: | --: | --: |
| node:http by hand | 1 | 15,360 | 11,870 to 16,040 | 3.43 | 17.4 | 68.0 | 160 + 61 |
| Tanda | 1 | 13,380 | 3,540 to 17,400 | 3.46 | 28.8 | 72.5 | 196 + 61 |
| NestJS, Fastify | 1 | 4,112 | 3,266 to 4,585 | 12.7 | 75.8 | 300 | 176 + 61 |
| NestJS, Express | 1 | 3,302 | 2,436 to 4,009 | 15.8 | 73.2 | 376 | 240 + 61 |
| node:http by hand | 4 | 43,450 | 29,150 to 57,450 | 0.775 | 11.1 | 88.0 | 160 + 61 |
| Tanda | 4 | 21,910 | 13,850 to 24,470 | 1.83 | 19.7 | 71.8 | 196 + 61 |
| NestJS, Fastify | 4 | 13,570 | 11,210 to 16,900 | 3.13 | 33.1 | 292 | 176 + 61 |
| NestJS, Express | 4 | 12,120 | 9,308 to 14,670 | 3.78 | 26.2 | 361 | 240 + 61 |

### `refused`: the same order with one quantity that is too large

| Server | Workers | Requests per second | Lowest to highest | p50 ms | p99 ms | Processor µs per request | Answer: headers + body, bytes |
| :-- | --: | --: | --: | --: | --: | --: | --: |
| node:http by hand | 1 | 16,100 | 11,420 to 16,480 | 3.37 | 18.0 | 66.6 | 173 + 17 |
| Tanda | 1 | 12,020 | 10,930 to 14,520 | 3.92 | 19.3 | 82.7 | 211 + 103 |
| NestJS, Fastify | 1 | 3,031 | 2,376 to 3,749 | 16.0 | 99.6 | 372 | 190 + 109 |
| NestJS, Express | 1 | 2,586 | 2,260 to 3,126 | 19.1 | 70.3 | 431 | 254 + 109 |
| node:http by hand | 4 | 53,010 | 18,760 to 57,570 | 0.710 | 9.01 | 70.2 | 173 + 17 |
| Tanda | 4 | 17,440 | 12,550 to 24,970 | 2.06 | 32.1 | 95.3 | 211 + 103 |
| NestJS, Express | 4 | 12,460 | 7,562 to 14,230 | 4.16 | 23.5 | 324 | 254 + 109 |
| NestJS, Fastify | 4 | 12,180 | 9,299 to 14,870 | 3.76 | 30.2 | 344 | 190 + 109 |

### The server itself

| Server | Workers | From the start to the first answer, ms | Memory after all cases, MB |
| :-- | --: | --: | --: |
| Tanda | 1 | 37.9 | 11.4 |
| Tanda | 4 | 47.9 | 12.4 |
| NestJS, Express | 1 | 1,096 | 125 |
| NestJS, Express | 4 | 1,894 | 489 |
| NestJS, Fastify | 1 | 883 | 124 |
| NestJS, Fastify | 4 | 1,509 | 497 |
| node:http by hand | 1 | 84.1 | 50.6 |
| node:http by hand | 4 | 243 | 166 |

### Where the answers differ

| Request that all refuse, or may refuse | Tanda | NestJS, Express | NestJS, Fastify | node:http by hand |
| :-- | --: | --: | --: | --: |
| a number as a text | 400 | 422 | 422 | 422 |
| no customer | 400 | 422 | 422 | 422 |
| a body that is no JSON | 400 | 400 | 400 | 400 |
| a field that nobody asked for | 201 | 201 | 201 | 201 |

The clients used at most 2.30 of the 12 processors (middle value of a row), in 4 threads.

<!-- end -->
