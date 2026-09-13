<script lang="ts">
  let { keys }: { keys: string[] } = $props();
</script>

<span class="keys">
  {#each keys as key, i (i)}<kbd>{key}</kbd>{/each}
</span>

<style>
  .keys {
    display: inline-flex;
    gap: var(--space-1);
  }

  kbd {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    box-sizing: border-box;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    border-bottom-width: 2px;
    background: var(--surface);
    color: var(--text);
    font-family: var(--font-mono);
    font-size: 11px;
    font-weight: 500;
    line-height: 1;
  }
</style>
