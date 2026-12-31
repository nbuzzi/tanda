// Starts the application with the adapter that ADAPTER names: express, which NestJS takes by itself, or fastify.
import "reflect-metadata";
import { NestFactory } from "@nestjs/core";
import { FastifyAdapter, NestFastifyApplication } from "@nestjs/platform-fastify";
import type { AddressInfo } from "node:net";
import { AppModule } from "./app";

const start: (listen: () => Promise<number>) => void = require("../../apps/start.cjs");

start(async () => {
  const quiet = { logger: false as const };
  const app = process.env.ADAPTER === "fastify" ? await NestFactory.create<NestFastifyApplication>(AppModule, new FastifyAdapter(), quiet) : await NestFactory.create(AppModule, quiet);
  await app.listen(0, "127.0.0.1");
  return (app.getHttpServer().address() as AddressInfo).port;
});
