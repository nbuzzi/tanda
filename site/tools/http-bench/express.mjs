import express from "express";
const app = express();
app.disable("x-powered-by");
app.get("/health", (_request, response) => response.json({ ok: true }));
app.listen(Number(process.argv[2]), "127.0.0.1");
