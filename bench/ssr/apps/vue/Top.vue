<script setup>
defineProps({ title: String, nav: Array });
</script>
<template>
  <header class="top">
    <h1>{{ title }}</h1>
    <nav><a v-for="link in nav" :key="link.href" :href="link.href">{{ link.text }}</a></nav>
  </header>
</template>
