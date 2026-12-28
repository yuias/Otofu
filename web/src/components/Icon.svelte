<script lang="ts" module>
  export type IconName =
    | 'undo'
    | 'redo'
    | 'left'
    | 'right'
    | 'minus'
    | 'plus'
    | 'down'
    | 'up'
    | 'close'
    | 'select'
    | 'enter'
    | 'lengths'
    | 'insert'
    | 'overwrite'
    | 'fold'
    | 'unfold'
    | 'grip'
    | 'check'
    | 'sharp'
    | 'flat'
    | 'natural'
    | 'dot'
    | 'Whole'
    | 'Half'
    | 'Quarter'
    | 'Eighth'
    | 'Sixteenth'
    | 'ThirtySecond'
    | 'rest'
    | 'grace'
    | 'system-break'
    | 'page-break'
    | 'kept';
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();

  const flagged: Partial<Record<IconName, number>> = { Eighth: 1, Sixteenth: 2, ThirtySecond: 3 };
  const flags = $derived(flagged[name] ?? 0);
</script>

<!-- Stroked on a 20-unit grid so every icon scales and recolours together. -->
<svg
  width={size}
  height={size}
  viewBox="0 0 20 20"
  fill="none"
  stroke="currentColor"
  stroke-width="1.5"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#if name === 'undo'}
    <path d="M7 4.5 3.5 8 7 11.5" /><path d="M4 8h8.5a4 4 0 0 1 0 8H10" />
  {:else if name === 'redo'}
    <path d="M13 4.5 16.5 8 13 11.5" /><path d="M16 8H7.5a4 4 0 0 0 0 8H10" />
  {:else if name === 'left'}
    <path d="M12 5l-5 5 5 5" />
  {:else if name === 'right'}
    <path d="M8 5l5 5-5 5" />
  {:else if name === 'minus'}
    <path d="M5 10h10" />
  {:else if name === 'plus'}
    <path d="M5 10h10M10 5v10" />
  {:else if name === 'down'}
    <path d="M6 8l4 4 4-4" />
  {:else if name === 'up'}
    <path d="M6 12l4-4 4 4" />
  {:else if name === 'close'}
    <path d="M6 6l8 8M14 6l-8 8" />
  {:else if name === 'select'}
    <path d="M5.5 3.5 15 9.2l-4.3 1.1-2.2 4.2z" />
  {:else if name === 'enter'}
    <path d="M4 16l.9-3.6 8.3-8.3 2.7 2.7-8.3 8.3z" /><path d="M11.6 5.7l2.7 2.7" />
  {:else if name === 'lengths'}
    <!-- A quarter note with an arrow to its right. -->
    <ellipse
      cx="5"
      cy="14.2"
      rx="3.4"
      ry="2.4"
      transform="rotate(-20 5 14.2)"
      fill="currentColor"
      stroke="none"
    />
    <path d="M8.1 13.3V2.8M11 9.5h6.5M14.8 6.8l2.7 2.7-2.7 2.7" />
  {:else if name === 'insert'}
    <path d="M5 4v12M8.5 10H16M13 7l3 3-3 3" />
  {:else if name === 'overwrite'}
    <path d="M4 6.5h12v7H4z M7 15l6-10" />
  {:else if name === 'fold'}
    <path d="M11 5 6 10l5 5M15 5l-5 5 5 5" />
  {:else if name === 'unfold'}
    <path d="M5 5l5 5-5 5M9 5l5 5-5 5" />
  {:else if name === 'check'}
    <path d="M5 10.5l3 3 7-7" />
  {:else if name === 'grip'}
    <g fill="currentColor" stroke="none">
      {#each [7, 13] as y (y)}
        {#each [5, 10, 15] as x (x)}<circle cx={x} cy={y} r="1.3" />{/each}
      {/each}
    </g>
  {:else if name === 'sharp'}
    <path d="M8.2 3v14M11.8 3v14" />
    <path d="M5.5 8.7l9-2.2M5.5 13.5l9-2.2" stroke-width="2.1" />
  {:else if name === 'flat'}
    <path d="M7 2.5v14.5c3.8-1.6 6.6-3.7 6.1-5.9-.5-2-3.3-1.9-6.1.2" />
  {:else if name === 'natural'}
    <path d="M7 2.5v11M13 6.5v11" />
    <path d="M7 8.5l6-1.8M7 13.3l6-1.8" stroke-width="2.1" />
  {:else if name === 'dot'}
    <circle cx="10" cy="10" r="2.3" fill="currentColor" stroke="none" />
  {:else if name === 'rest'}
    <!-- An eighth rest. -->
    <circle cx="7.2" cy="6.6" r="1.9" fill="currentColor" stroke="none" />
    <path d="M7.2 8.3c1.9.8 4.1.3 6.1-2.3L9.2 17" />
  {:else if name === 'grace'}
    <!-- A small eighth note with a stroke through its stem. -->
    <ellipse
      cx="8"
      cy="13.6"
      rx="2.7"
      ry="2"
      transform="rotate(-20 8 13.6)"
      fill="currentColor"
      stroke="none"
    />
    <path d="M10.5 13V4.5" />
    <path d="M10.5 4.5c.2 2.2 3.4 2.8 3.2 5.6" />
    <path d="M7.2 10.8l7.4-5" stroke-width="1.2" />
  {:else if name === 'system-break'}
    <!-- A return arrow. -->
    <path d="M16 4v5a3 3 0 0 1-3 3H4.5M8 8.5 4.5 12 8 15.5" />
  {:else if name === 'page-break'}
    <!-- A return arrow in a page. -->
    <path d="M3.5 2.5h9l4 4v11h-13z" />
    <path d="M13 8v4H7.5M9.5 10l-2 2 2 2" />
  {:else if name === 'kept'}
    <!-- A padlock. -->
    <path d="M4.5 9h11v8h-11zM7 9V6.5a3 3 0 0 1 6 0V9" />
  {:else if name === 'Whole'}
    <ellipse cx="10" cy="10" rx="4.6" ry="3.1" transform="rotate(-20 10 10)" stroke-width="1.7" />
  {:else}
    {#if name === 'Half'}
      <ellipse cx="7.6" cy="14.2" rx="3.4" ry="2.4" transform="rotate(-20 7.6 14.2)" />
    {:else}
      <ellipse
        cx="7.6"
        cy="14.2"
        rx="3.4"
        ry="2.4"
        transform="rotate(-20 7.6 14.2)"
        fill="currentColor"
        stroke="none"
      />
    {/if}
    <path d="M10.7 13.3V2.8" />
    {#each Array.from({ length: flags }, (_, i) => i) as i (i)}
      <path d="M10.7 {2.8 + i * 3.2}c.3 2.6 4.3 3.2 4 6.6" />
    {/each}
  {/if}
</svg>

<style>
  svg {
    display: block;
    flex-shrink: 0;
  }
</style>
