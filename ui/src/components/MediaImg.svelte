<script lang="ts">
  import { mediaUrl } from "../lib/api";

  let { id, thumb = false, alt = "", class: cls = "" }: { id: string; thumb?: boolean; alt?: string; class?: string } = $props();

  let src = $state("");
  $effect(() => {
    let cancelled = false;
    mediaUrl(id, thumb).then((u) => {
      if (!cancelled) src = u;
    });
    return () => (cancelled = true);
  });
</script>

{#if src}<img {src} {alt} class={cls} loading="lazy" decoding="async" draggable="false" />{/if}
