<script lang="ts">
  import {
    cap,
    colour,
    key,
    pathData,
    SMUFL_EM,
    type FontSpec,
    type Page,
  } from '../lib/drawlist';

  let {
    page,
    fonts,
    family,
    capHeight,
    selected = new Set<string>(),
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
    /// Which sources are drawn as selected, by `key`.
    selected?: Set<string>;
    zoom?: number;
    onpick?: (x: number, y: number) => void;
  } = $props();

  // The page is laid out in staff spaces, so the viewBox is the page measured
  // in them and the zoom is how many screen pixels one of them takes.
  const width = $derived(page.size.width_mm / page.staff_space_mm);
  const height = $derived(page.size.height_mm / page.staff_space_mm);

  // Every shape takes its ink from `color`, whichever of fill and stroke it
  // happens to use, so marking one selected is a class and nothing else: no
  // geometry is worked out again and no element is replaced.
  function picked(source: string | undefined): boolean {
    return source !== undefined && selected.has(source);
  }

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
    {@const source = key(item.source)}
    {#if 'Line' in item.draw}
      <!-- Straight strokes are not antialiased: a staff line under one device
           pixel wide greys out instead of staying a line. -->
      <line
        data-source={source}
        class:picked={picked(source)}
        x1={item.draw.Line.from.x}
        y1={item.draw.Line.from.y}
        x2={item.draw.Line.to.x}
        y2={item.draw.Line.to.y}
        color={colour(item.draw.Line.ink)}
        stroke="currentColor"
        stroke-width={item.draw.Line.thickness}
        stroke-linecap={cap(item.draw.Line.cap)}
        shape-rendering="crispEdges"
      />
    {:else if 'Glyph' in item.draw}
      <text
        data-source={source}
        class:picked={picked(source)}
        x={item.draw.Glyph.origin.x}
        y={item.draw.Glyph.origin.y}
        color={colour(item.draw.Glyph.ink)}
        fill="currentColor"
        font-family={face(item.draw.Glyph.font)}
        font-size={SMUFL_EM * item.draw.Glyph.scale}
      >{item.draw.Glyph.codepoint}</text>
    {:else if 'Text' in item.draw}
      <text
        data-source={source}
        class:picked={picked(source)}
        x={item.draw.Text.origin.x}
        y={item.draw.Text.origin.y}
        color={colour(item.draw.Text.ink)}
        fill="currentColor"
        font-family={face(item.draw.Text.font)}
        font-size={item.draw.Text.size / capHeight}
        font-style={fonts[item.draw.Text.font]?.style.italic ? 'italic' : 'normal'}
        font-weight={fonts[item.draw.Text.font]?.style.bold ? 'bold' : 'normal'}
        text-anchor={anchor[item.draw.Text.align]}
      >{item.draw.Text.content}</text>
    {:else if 'Path' in item.draw}
      <path
        data-source={source}
        class:picked={picked(source)}
        d={pathData(item.draw.Path.path.commands)}
        color={colour(item.draw.Path.ink)}
        fill={item.draw.Path.paint === 'Fill' ? 'currentColor' : 'none'}
        stroke={item.draw.Path.paint === 'Fill' ? 'none' : 'currentColor'}
        stroke-width={item.draw.Path.paint === 'Fill'
          ? undefined
          : item.draw.Path.paint.Stroke.width}
        stroke-linecap={item.draw.Path.paint === 'Fill'
          ? undefined
          : cap(item.draw.Path.paint.Stroke.cap)}
      />
    {/if}
  {/each}
</svg>

<style>
  svg {
    display: block;
    box-shadow: 0 1px 6px rgb(0 0 0 / 0.25);
  }

  .picked {
    color: #1a6fd4;
  }
</style>
