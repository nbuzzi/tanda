// React and Preact: the same source, built once for each.
const left = (stock) => (stock === 0 ? "badge out" : stock < 10 ? "badge low" : "badge");

function Badge({ stock }) {
  return <span className={left(stock)}>{stock === 0 ? "Sold out" : `${stock} left`}</span>;
}

function Card({ product }) {
  return (
    <article className="card" id={`p${product.id}`}>
      <h2><a href={`/products/${product.id}`}>{product.name}</a></h2>
      <p className="about">{product.about}</p>
      <p className="price"><strong>{product.price}</strong><Badge stock={product.stock} /></p>
      <ul className="tags">{product.tags.map((tag) => <li key={tag}>{tag}</li>)}</ul>
      <button type="button" disabled={product.stock === 0}>Add to cart</button>
    </article>
  );
}

function Row({ product }) {
  return (
    <tr id={`p${product.id}`}>
      <td>{product.id}</td>
      <td><a href={`/products/${product.id}`}>{product.name}</a></td>
      <td>{product.price}</td>
      <td><Badge stock={product.stock} /></td>
    </tr>
  );
}

function Top({ title, nav }) {
  return (
    <header className="top">
      <h1>{title}</h1>
      <nav>{nav.map((link) => <a key={link.href} href={link.href}>{link.text}</a>)}</nav>
    </header>
  );
}

export function Page({ page, data }) {
  return (
    <main className={page}>
      <Top title={data.title} nav={data.nav} />
      {page === "shop" ? (
        <section className="grid">{data.products.map((product) => <Card key={product.id} product={product} />)}</section>
      ) : (
        <table>
          <thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead>
          <tbody>{data.products.map((product) => <Row key={product.id} product={product} />)}</tbody>
        </table>
      )}
      <footer><p>{`${data.products.length} products`}</p></footer>
    </main>
  );
}
