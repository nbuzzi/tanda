import { renderToStaticMarkup } from "preact-render-to-string";
import { Page } from "./jsx.jsx";

export const render = (page, data) => renderToStaticMarkup(<Page page={page} data={data} />);
