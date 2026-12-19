import { useEffect, useRef, useState } from "react";
import type { ToolkitSourceDto } from "../types/bakwan";

export function useActivePdfSource(sources: ToolkitSourceDto[]) {
  const [selectedSourceId, setSelectedSourceId] = useState<number | null>(
    () => sources[sources.length - 1]?.id ?? null,
  );
  const prevSourceCountRef = useRef(sources.length);

  useEffect(() => {
    const len = sources.length;
    const latest = sources[len - 1] ?? null;
    if (len > prevSourceCountRef.current && latest) {
      setSelectedSourceId(latest.id);
    } else if (!sources.some((s) => s.id === selectedSourceId)) {
      setSelectedSourceId(latest?.id ?? null);
    }
    prevSourceCountRef.current = len;
  }, [sources, selectedSourceId]);

  const activeSource =
    sources.find((s) => s.id === selectedSourceId) ??
    sources[sources.length - 1] ??
    null;

  return { selectedSourceId, setSelectedSourceId, activeSource };
}
