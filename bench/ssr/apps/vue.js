import { createSSRApp } from "vue";
import { renderToString } from "vue/server-renderer";
import Page from "./vue/Page.vue";

export const render = (page, data) => renderToString(createSSRApp(Page, { page, data }));
