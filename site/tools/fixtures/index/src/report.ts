import { loadConfig } from "./config.ts";
export const length = () => loadConfig("report").length;
