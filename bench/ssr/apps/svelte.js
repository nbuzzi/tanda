import { render as svelte } from "svelte/server";
import Page from "./svelte/Page.svelte";

export const render = (page, data) => svelte(Page, { props: { page, data } }).body;
