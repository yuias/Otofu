<script lang="ts" module>
  export type Hint = { keys: string[]; label: string };
</script>

<script lang="ts">
  import Keys from './Keys.svelte';

  let { status, hints }: { status: string; hints: Hint[] } = $props();
</script>

<footer>
  <span class="status" role="status">{status}</span>
  <ul class="hints">
    {#each hints as hint (hint.label)}
      <li>
        {#if hint.keys.length > 0}<Keys keys={hint.keys} />{/if}
        <span>{hint.label}</span>
      </li>
    {/each}
  </ul>
</footer>

<style>
  footer {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    height: var(--status-height);
    padding: 0 14px;
    box-sizing: border-box;
    background: var(--surface);
    border-top: 1px solid var(--border);
    font-size: var(--text-sm);
    color: var(--muted);
  }

  .status {
    color: var(--text);
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hints {
    display: flex;
    align-items: center;
    gap: 14px;
    margin: 0 0 0 auto;
    padding: 0;
    list-style: none;
    white-space: nowrap;
    overflow: hidden;
  }

  li {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
