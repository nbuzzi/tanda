<script setup>
import Badge from "./Badge.vue";
defineProps({ product: Object });
</script>
<template>
  <tr :id="`p${product.id}`">
    <td>{{ product.id }}</td>
    <td><a :href="`/products/${product.id}`">{{ product.name }}</a></td>
    <td>{{ product.price }}</td>
    <td><Badge :stock="product.stock" /></td>
  </tr>
</template>
