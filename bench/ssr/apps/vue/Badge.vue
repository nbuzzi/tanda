<script setup>
defineProps({ stock: Number });
const left = (stock) => (stock === 0 ? "badge out" : stock < 10 ? "badge low" : "badge");
</script>
<template><span :class="left(stock)">{{ stock === 0 ? "Sold out" : `${stock} left` }}</span></template>
