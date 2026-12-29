<script>
  import Card from "./Card.svelte";
  import Row from "./Row.svelte";
  import Top from "./Top.svelte";
  let { page, data } = $props();
</script>
<main class={page}>
  <Top title={data.title} nav={data.nav} />
  {#if page === "shop"}
    <section class="grid">{#each data.products as product (product.id)}<Card {product} />{/each}</section>
  {:else}
    <table>
      <thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead>
      <tbody>{#each data.products as product (product.id)}<Row {product} />{/each}</tbody>
    </table>
  {/if}
  <footer><p>{`${data.products.length} products`}</p></footer>
</main>
