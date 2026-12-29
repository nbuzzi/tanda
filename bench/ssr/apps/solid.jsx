import { For, Show } from "solid-js";
import { renderToString } from "solid-js/web";

const left = (stock) => (stock === 0 ? "badge out" : stock < 10 ? "badge low" : "badge");

function Badge(props) {
  return <span class={left(props.stock)}>{props.stock === 0 ? "Sold out" : `${props.stock} left`}</span>;
}

function Card(props) {
  return (
    <article class="card" id={`p${props.product.id}`}>
      <h2><a href={`/products/${props.product.id}`}>{props.product.name}</a></h2>
      <p class="about">{props.product.about}</p>
      <p class="price"><strong>{props.product.price}</strong><Badge stock={props.product.stock} /></p>
      <ul class="tags"><For each={props.product.tags}>{(tag) => <li>{tag}</li>}</For></ul>
      <button type="button" disabled={props.product.stock === 0}>Add to cart</button>
    </article>
  );
}

function Row(props) {
  return (
    <tr id={`p${props.product.id}`}>
      <td>{props.product.id}</td>
      <td><a href={`/products/${props.product.id}`}>{props.product.name}</a></td>
      <td>{props.product.price}</td>
      <td><Badge stock={props.product.stock} /></td>
    </tr>
  );
}

function Top(props) {
  return (
    <header class="top">
      <h1>{props.title}</h1>
      <nav><For each={props.nav}>{(link) => <a href={link.href}>{link.text}</a>}</For></nav>
    </header>
  );
}

function Page(props) {
  const table = (
    () => <table>
      <thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead>
      <tbody><For each={props.data.products}>{(product) => <Row product={product} />}</For></tbody>
    </table>
  );
  return (
    <main class={props.page}>
      <Top title={props.data.title} nav={props.data.nav} />
      <Show when={props.page === "shop"} fallback={table()}>
        <section class="grid"><For each={props.data.products}>{(product) => <Card product={product} />}</For></section>
      </Show>
      <footer><p>{`${props.data.products.length} products`}</p></footer>
    </main>
  );
}

export const render = (page, data) => renderToString(() => <Page page={page} data={data} />);
