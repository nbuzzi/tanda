import { loadConfig } from "./config.ts";
export const start = () => loadConfig("server");
export const restart = () => loadConfig("restart");
