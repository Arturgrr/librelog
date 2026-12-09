import { type NodeViewComponentProps } from "@handlewithcare/react-prosemirror";
import { useLingui } from "@lingui/react/macro";
import { createContext, forwardRef, useContext } from "react";

import { NotePencil } from "@anlg/ui/components/icons";

import {
  CitationChip,
  CitationPreview,
} from "~/session/citations/citation-chip";
import { formatCitationTime } from "~/session/citations/markers";
import { openCitedSource } from "~/session/citations/open";

export const SourceRefSessionContext = createContext<string | null>(null);

export const SourceRefView = forwardRef<
  HTMLSpanElement,
  NodeViewComponentProps
>(function SourceRefView({ nodeProps, ...htmlAttrs }, ref) {
  const { t } = useLingui();
  const sessionId = useContext(SourceRefSessionContext);
  const { source, startMs, excerpt } = nodeProps.node.attrs as {
    source: string;
    startMs: number | null;
    excerpt: string | null;
  };
  const isNote = source === "note";
  const time = typeof startMs === "number" ? startMs : null;
  const timestamp = time === null ? null : formatCitationTime(time);

  return (
    <span ref={ref} {...htmlAttrs}>
      <CitationChip
        label={
          isNote ? (
            <NotePencil aria-hidden="true" className="size-2.5" />
          ) : timestamp !== null ? (
            timestamp
          ) : (
            t`Source`
          )
        }
        ariaLabel={
          isNote
            ? t`Open your notes`
            : timestamp !== null
              ? t`Open the transcript at ${timestamp}`
              : t`Open the transcript`
        }
        preview={
          isNote ? (
            <CitationPreview title={t`Your notes`} time={null} excerpt={null} />
          ) : (
            <CitationPreview
              title={t`Transcript`}
              time={time}
              excerpt={excerpt}
            />
          )
        }
        onOpen={() => {
          if (!sessionId) return;
          openCitedSource(sessionId, isNote ? { note: true } : { ms: time });
        }}
      />
    </span>
  );
});
