<script lang="ts">
  import { Tooltip } from 'bits-ui';
  import type { Snippet } from 'svelte';
  import Keys from './Keys.svelte';

  let {
    label,
    keys = [],
    side = 'bottom',
    trigger,
  }: {
    label: string;
    /// The shortcut, shown beside the name so a click teaches the key.
    keys?: string[];
    side?: 'top' | 'right' | 'bottom' | 'left';
    /// Renders the control, spreading the props it is handed onto it.
    trigger: Snippet<[Record<string, unknown>]>;
  } = $props();
</script>

<Tooltip.Root>
  <Tooltip.Trigger>
    {#snippet child({ props })}{@render trigger(props)}{/snippet}
  </Tooltip.Trigger>
  <Tooltip.Portal>
    <Tooltip.Content {side} sideOffset={8} class="tip">
      {label}
      {#if keys.length > 0}<Keys {keys} />{/if}
    </Tooltip.Content>
  </Tooltip.Portal>
</Tooltip.Root>
