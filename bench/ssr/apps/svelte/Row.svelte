<script>
  import Badge from "./Badge.svelte";
  let { product } = $props();
</script>
<tr id={`p${product.id}`}>
  <td>{product.id}</td>
  <td><a href={`/products/${product.id}`}>{product.name}</a></td>
  <td>{product.price}</td>
  <td><Badge stock={product.stock} /></td>
</tr>
