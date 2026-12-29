<script setup>
import Card from "./Card.vue";
import Row from "./Row.vue";
import Top from "./Top.vue";
defineProps({ page: String, data: Object });
</script>
<template>
  <main :class="page">
    <Top :title="data.title" :nav="data.nav" />
    <section v-if="page === 'shop'" class="grid"><Card v-for="product in data.products" :key="product.id" :product="product" /></section>
    <table v-else>
      <thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead>
      <tbody><Row v-for="product in data.products" :key="product.id" :product="product" /></tbody>
    </table>
    <footer><p>{{ `${data.products.length} products` }}</p></footer>
  </main>
</template>
