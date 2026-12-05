<script lang="ts">
  import { onMount } from "svelte";
  import { forceRadial } from "d3-force";
  import { api } from "../lib/api";
  import { toLevel } from "../lib/format";
  import { t } from "../lib/i18n";
  import { go } from "../lib/router.svelte";
  import type { GraphData, GraphLink, GraphNode } from "../lib/types";

  type Node = GraphNode & { x?: number; y?: number; fx?: number; fy?: number; level: number };
  type Link = Omit<GraphLink, "source" | "target"> & { source: string | Node; target: string | Node };

  let container: HTMLDivElement;
  let data = $state<GraphData | null>(null);
  let hideDeceased = $state(false);
  let minLevel = $state(0);
  let hovered: Node | null = null;
  let graph: any;

  /** Ring radius for a closeness level: level 5 sits closest to you. */
  const ringRadius = (level: number) => 70 + (5 - level) * 60;

  function css(name: string) {
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  }

  function visible(d: GraphData) {
    const nodes: Node[] = d.nodes
      .filter((n) => n.is_me || ((!hideDeceased || !n.is_deceased) && toLevel(n.closeness) >= minLevel))
      .map((n) => ({ ...n, level: n.is_me ? 6 : toLevel(n.closeness), ...(n.is_me ? { fx: 0, fy: 0 } : {}) }));
    const ids = new Set(nodes.map((n) => n.id));
    const links: Link[] = d.links.filter((l) => ids.has(l.source) && ids.has(l.target)).map((l) => ({ ...l }));
    return { nodes, links };
  }

  const endId = (e: string | Node) => (typeof e === "string" ? e : e.id);

  onMount(() => {
    let destroyed = false;
    let observer: ResizeObserver | undefined;

    (async () => {
      const [{ default: ForceGraph }, d] = await Promise.all([import("force-graph"), api.graph()]);
      if (destroyed) return;
      data = d;
      const colors = {
        ink: css("--ink"),
        muted: css("--muted"),
        faint: css("--faint"),
        line: css("--line"),
        accent: css("--accent"),
        surface: css("--surface"),
      };
      const neighbours = () => {
        const m = new Map<string, Set<string>>();
        for (const l of graph.graphData().links as Link[]) {
          const a = endId(l.source), b = endId(l.target);
          if (!m.has(a)) m.set(a, new Set());
          if (!m.has(b)) m.set(b, new Set());
          m.get(a)!.add(b);
          m.get(b)!.add(a);
        }
        return m;
      };
      let near = new Map<string, Set<string>>();
      const lit = (id: string) => !hovered || hovered.id === id || near.get(hovered.id)?.has(id);

      graph = new ForceGraph<Node, Link>(container)
        .backgroundColor("rgba(0,0,0,0)")
        .nodeId("id")
        .nodeLabel(() => "")
        .linkColor((l: Link) => {
          const a = endId(l.source), b = endId(l.target);
          const on = !hovered || a === hovered.id || b === hovered.id;
          return on ? (l.kind === "me" ? colors.line : colors.faint) : `${colors.line}55`;
        })
        .linkWidth((l: Link) => (l.kind === "me" ? 0.6 : 1.3))
        .linkLineDash((l: Link) => (l.ended || l.kind === "colleague" || l.kind === "classmate" ? [3, 3] : null))
        .onRenderFramePre((ctx: CanvasRenderingContext2D, scale: number) => {
          // Closeness rings, labelled at the top.
          ctx.save();
          ctx.strokeStyle = colors.line;
          ctx.lineWidth = 1 / scale;
          ctx.fillStyle = colors.faint;
          ctx.font = `${11 / scale}px system-ui, sans-serif`;
          ctx.textAlign = "center";
          for (let l = 5; l >= 0; l--) {
            const r = ringRadius(l);
            ctx.beginPath();
            ctx.setLineDash([2 / scale, 4 / scale]);
            ctx.arc(0, 0, r, 0, Math.PI * 2);
            ctx.stroke();
            ctx.fillText(t(`closeness.${l}`), 0, -r - 4 / scale);
          }
          ctx.restore();
        })
        .nodeCanvasObject((n: Node, ctx: CanvasRenderingContext2D, scale: number) => {
          const r = n.is_me ? 9 : 4 + Math.min(5, n.degree * 0.7);
          const on = lit(n.id);
          const color = n.is_me ? colors.accent : n.color || colors.muted;
          ctx.globalAlpha = on ? 1 : 0.2;
          ctx.beginPath();
          ctx.arc(n.x!, n.y!, r, 0, Math.PI * 2);
          if (n.is_deceased) {
            ctx.fillStyle = colors.surface;
            ctx.fill();
            ctx.strokeStyle = color;
            ctx.lineWidth = 1.5;
            ctx.stroke();
          } else {
            ctx.fillStyle = color;
            ctx.fill();
          }
          // Names appear when zoomed in, for close people, and on hover.
          const showLabel = n.is_me || scale > 1.4 || n.level >= 4 || (hovered && on);
          if (showLabel) {
            const size = (n.is_me ? 13 : 11.5) / Math.max(scale, 0.8);
            ctx.font = `${n.is_me || hovered?.id === n.id ? 600 : 400} ${size}px "Literata Variable", Georgia, serif`;
            ctx.textAlign = "center";
            ctx.textBaseline = "top";
            ctx.lineWidth = 3 / scale;
            ctx.strokeStyle = colors.surface;
            ctx.strokeText(n.name, n.x!, n.y! + r + 2);
            ctx.fillStyle = n.is_deceased ? colors.muted : colors.ink;
            ctx.fillText(n.name, n.x!, n.y! + r + 2);
          }
          ctx.globalAlpha = 1;
        })
        .nodePointerAreaPaint((n: Node, color: string, ctx: CanvasRenderingContext2D) => {
          ctx.fillStyle = color;
          ctx.beginPath();
          ctx.arc(n.x!, n.y!, 12, 0, Math.PI * 2);
          ctx.fill();
        })
        .onNodeHover((n: Node | null) => {
          hovered = n;
          container.style.cursor = n ? "pointer" : "grab";
        })
        .onNodeClick((n: Node) => go(`/person/${n.id}`))
        .onNodeDragEnd((n: Node) => {
          if (n.is_me) {
            n.fx = 0;
            n.fy = 0;
          }
        })
        .cooldownTime(4000)
        .graphData(visible(d));

      graph.d3Force("charge").strength(-90);
      graph.d3Force("center", null);
      graph
        .d3Force("link")
        .distance((l: Link) => {
          const target = l.target as Node;
          return l.kind === "me" || endId(l.source) === d.nodes.find((x) => x.is_me)?.id
            ? ringRadius(target.level ?? 1)
            : 60;
        })
        .strength((l: Link) => (l.kind === "me" ? 0.05 : 0.15));
      graph.d3Force(
        "radial",
        forceRadial<Node>((n) => (n.is_me ? 0 : ringRadius(n.level)), 0, 0).strength(0.55),
      );
      near = neighbours();
      graph.onEngineStop(() => (near = neighbours()));

      const fit = () => graph.width(container.clientWidth).height(container.clientHeight);
      fit();
      observer = new ResizeObserver(fit);
      observer.observe(container);
      setTimeout(() => graph.zoomToFit(600, 40), 900);
    })();

    return () => {
      destroyed = true;
      observer?.disconnect();
      graph?._destructor?.();
    };
  });

  $effect(() => {
    // Re-filter when the controls change.
    const d = data;
    hideDeceased;
    minLevel;
    if (graph && d) graph.graphData(visible(d));
  });
</script>

<div class="wrap">
  <header class="bar">
    <h1>{t("graph.title")}</h1>
    <div class="controls">
      <label class="check"><input type="checkbox" bind:checked={hideDeceased} /> {t("graph.hide_deceased")}</label>
      <label class="range">
        {t("graph.min_closeness")}
        <input type="range" min="0" max="5" step="1" bind:value={minLevel} />
        <span>{t(`closeness.${minLevel}`)}</span>
      </label>
      <button class="btn" onclick={() => graph?.zoomToFit(500, 40)}>{t("graph.fit")}</button>
    </div>
  </header>
  <div class="canvas" bind:this={container} role="img" aria-label={t("graph.aria")}></div>
  {#if data && data.nodes.length <= 1}
    <p class="hint muted">{t("graph.empty")}</p>
  {/if}
</div>

<style>
  .wrap {
    height: 100%;
    display: grid;
    grid-template-rows: auto 1fr;
    position: relative;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 12px 24px;
    padding: 20px 28px 12px;
    border-bottom: 1px solid var(--line);
  }
  h1 {
    font-size: var(--step-3);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 16px;
    font-size: var(--step--1);
  }
  .check,
  .range {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .range span {
    min-width: 7em;
    color: var(--muted);
  }
  .canvas {
    min-height: 0;
    overflow: hidden;
    cursor: grab;
  }
  .hint {
    position: absolute;
    bottom: 24px;
    left: 28px;
    margin: 0;
  }
  @media (max-width: 760px) {
    .bar {
      padding: 14px 16px 10px;
    }
  }
</style>
