import { renderToStaticMarkup } from "react-dom/server";
import { Page } from "./jsx.jsx";

export const render = (page, data) => renderToStaticMarkup(<Page page={page} data={data} />);
