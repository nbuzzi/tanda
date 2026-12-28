<script setup>
import Badge from "./Badge.vue";
defineProps({ product: Object });
</script>
<template>
  <article class="card" :id="`p${product.id}`">
    <h2><a :href="`/products/${product.id}`">{{ product.name }}</a></h2>
    <p class="about">{{ product.about }}</p>
    <p class="price"><strong>{{ product.price }}</strong><Badge :stock="product.stock" /></p>
    <ul class="tags"><li v-for="tag in product.tags" :key="tag">{{ tag }}</li></ul>
    <button type="button" :disabled="product.stock === 0">Add to cart</button>
  </article>
</template>
