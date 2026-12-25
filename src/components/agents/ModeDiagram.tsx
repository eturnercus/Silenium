/** Схема режима: кружки — агенты, цветной — тот, кто планирует, выбирает или подводит итог. */
type Shape = { nodes: [number, number, ("lead" | "dim")?][]; lines: string };

const SHAPES: Record<string, Shape> = {
  sequential: { nodes: [[12, 24], [40, 24], [68, 24]], lines: "M18 24h16M46 24h16" },
  round_robin: { nodes: [[40, 9], [20, 37], [60, 37]], lines: "M46 11c9 4 14 12 14 20M54 40c-9 3-19 3-28 0M20 31c0-8 5-16 14-20" },
  parallel: { nodes: [[14, 9], [14, 24], [14, 39], [66, 24, "lead"]], lines: "M20 10l40 12M20 24h40M20 38l40-12" },
  hierarchical: { nodes: [[40, 9, "lead"], [14, 38], [40, 38], [66, 38]], lines: "M36 13L18 33M40 15v17M44 13l18 20" },
  voting: { nodes: [[12, 10], [12, 24], [12, 38], [44, 24, "lead"]], lines: "M18 12l20 10M18 24h20M18 36l20-10M56 24l5 6 10-13" },
  debate: { nodes: [[14, 24], [66, 24]], lines: "M21 20c12-8 26-8 38 0M59 28c-12 8-26 8-38 0" },
  chain_of_thought: { nodes: [[10, 40], [30, 29], [50, 18], [70, 7, "lead"]], lines: "M15 37l10-5M35 26l10-5M55 15l10-5" },
  smart_router: { nodes: [[14, 24, "lead"], [64, 9, "dim"], [64, 24], [64, 39, "dim"]], lines: "M21 24h36" },
  map_reduce: { nodes: [[10, 24, "lead"], [40, 9], [40, 24], [40, 39], [70, 24, "lead"]], lines: "M15 21l20-10M16 24h18M15 27l20 10M45 11l20 10M46 24h18M45 37l20-10" },
  expert_panel: { nodes: [[12, 32], [30, 14], [50, 14], [68, 32], [40, 40, "lead"]], lines: "M18 34l16 5M32 20l6 14M48 20l-6 14M62 34l-16 5" },
};

export function ModeDiagram({ mode }: { mode: string }) {
  const shape = SHAPES[mode] ?? SHAPES.sequential;
  return (
    <svg className="mode-diagram" viewBox="0 0 80 48" aria-hidden>
      <path d={shape.lines} />
      {shape.nodes.map(([x, y, kind]) => <circle key={`${x}-${y}`} cx={x} cy={y} r={5} className={kind} />)}
    </svg>
  );
}
