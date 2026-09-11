<script lang="ts">
  import {
    cap,
    colour,
    pathData,
    SMUFL_EM,
    type DrawItem,
    type FontSpec,
    type Page,
  } from '../lib/drawlist';

  let {
    page,
    fonts,
    family,
    capHeight,
    zoom = 4,
    onpick,
  }: {
    page: Page;
    fonts: FontSpec[];
    /// What written text is set in, as a CSS font-family list.
    family: string;
    /// Cap height of the face the engraver measured against, as a fraction of
    /// one em. A text item's size is a cap height, so this is what turns it
    /// into a font size.
    capHeight: number;
    zoom?: number;
    onpick?: (x: number, y: number) => void;
  } = $props();

  // The page is laid out in staff spaces, so the viewBox is the page measured
  // in them and the zoom is how many screen pixels one of them takes.
  const width = $derived(page.size.width_mm / page.staff_space_mm);
  const height = $derived(page.size.height_mm / page.staff_space_mm);

  const anchor = { Start: 'start', Center: 'middle', End: 'end' } as const;

  // The drawing list names a text font as the generic `serif`, which the two
  // native backends resolve against the faces they hold. In a browser that
  // word would reach the DOM and be answered by whatever the reader's system
  // supplies, which is not the face the widths were measured from.
  function face(index: number): string {
    const font = fonts[index];
    if (!font) return family;
    return font.kind === 'Text' ? family : font.family;
  }

  function click(event: MouseEvent) {
    if (!onpick) return;
    const target = event.currentTarget as SVGSVGElement;
    const box = target.getBoundingClientRect();
    onpick(
      ((event.clientX - box.left) / box.width) * width,
      ((event.clientY - box.top) / box.height) * height,
    );
  }
</script>

<svg
  viewBox="0 0 {width} {height}"
  width={width * zoom}
  height={height * zoom}
  onclick={click}
  role="presentation"
>
  <rect width={width} height={height} fill="#ffffff" />
  {#each page.items as item (item)}
    {#if 'Line' in item}
      <!-- Straight strokes are not antialiased: a staff line under one device
           pixel wide greys out instead of staying a line. -->
      <line
        x1={item.Line.from.x}
        y1={item.Line.from.y}
        x2={item.Line.to.x}
        y2={item.Line.to.y}
        stroke={colour(item.Line.ink)}
        stroke-width={item.Line.thickness}
        stroke-linecap={cap(item.Line.cap)}
        shape-rendering="crispEdges"
      />
    {:else if 'Glyph' in item}
      <text
        x={item.Glyph.origin.x}
        y={item.Glyph.origin.y}
        fill={colour(item.Glyph.ink)}
        font-family={face(item.Glyph.font)}
        font-size={SMUFL_EM * item.Glyph.scale}
      >{item.Glyph.codepoint}</text>
    {:else if 'Text' in item}
      <text
        x={item.Text.origin.x}
        y={item.Text.origin.y}
        fill={colour(item.Text.ink)}
        font-family={face(item.Text.font)}
        font-size={item.Text.size / capHeight}
        font-style={fonts[item.Text.font]?.style.italic ? 'italic' : 'normal'}
        font-weight={fonts[item.Text.font]?.style.bold ? 'bold' : 'normal'}
        text-anchor={anchor[item.Text.align]}
      >{item.Text.content}</text>
    {:else if 'Path' in item}
      <path
        d={pathData(item.Path.path.commands)}
        fill={item.Path.paint === 'Fill' ? colour(item.Path.ink) : 'none'}
        stroke={item.Path.paint === 'Fill' ? 'none' : colour(item.Path.ink)}
        stroke-width={item.Path.paint === 'Fill' ? undefined : item.Path.paint.Stroke.width}
        stroke-linecap={item.Path.paint === 'Fill' ? undefined : cap(item.Path.paint.Stroke.cap)}
      />
    {/if}
  {/each}
</svg>

<style>
  svg {
    display: block;
    box-shadow: 0 1px 6px rgb(0 0 0 / 0.25);
  }
</style>
