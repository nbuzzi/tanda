<script>
  let { title, nav } = $props();
</script>
<header class="top">
  <h1>{title}</h1>
  <nav>{#each nav as link (link.href)}<a href={link.href}>{link.text}</a>{/each}</nav>
</header>
