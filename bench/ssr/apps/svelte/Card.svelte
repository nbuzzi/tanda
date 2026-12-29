<script>
  import Badge from "./Badge.svelte";
  let { product } = $props();
</script>
<article class="card" id={`p${product.id}`}>
  <h2><a href={`/products/${product.id}`}>{product.name}</a></h2>
  <p class="about">{product.about}</p>
  <p class="price"><strong>{product.price}</strong><Badge stock={product.stock} /></p>
  <ul class="tags">{#each product.tags as tag (tag)}<li>{tag}</li>{/each}</ul>
  <button type="button" disabled={product.stock === 0}>Add to cart</button>
</article>
