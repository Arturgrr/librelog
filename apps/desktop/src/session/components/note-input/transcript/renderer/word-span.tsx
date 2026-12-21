import { Fragment, memo, useMemo } from "react";

import { cn } from "@anlg/utils";

import type { HighlightSegment } from "./utils";

import { wordConfidenceLevel } from "~/stt/confidence";
import type { SegmentWord } from "~/stt/live-segment";
import { isTranscriptWordSeekable } from "~/stt/timing";

interface WordSpanProps {
  word: SegmentWord;
  displayText: string;
  audioExists: boolean;
  onClickWord: (word: SegmentWord) => void;
  highlightSegments?: HighlightSegment[];
  isActiveMatch?: boolean;
  marked?: boolean;
  showConfidence?: boolean;
}

export const WordSpan = memo(function WordSpan(props: WordSpanProps) {
  const content = useHighlightedContent(
    props.word,
    props.displayText,
    props.highlightSegments,
    props.isActiveMatch ?? false,
  );
  const canSeek = props.audioExists && isTranscriptWordSeekable(props.word);
  const confidence = props.showConfidence
    ? wordConfidenceLevel(props.word)
    : null;
  const className = useMemo(
    () =>
      cn([
        canSeek && "hover:bg-accent/60 cursor-pointer",
        !props.word.is_final && ["opacity-60", "italic"],
        props.marked && "bg-primary/15 rounded-xs",
        // An underline, not a fill, so it never hides search matches or marks.
        confidence && "underline decoration-2 underline-offset-4",
        confidence === "low" && "decoration-red-500/60",
        confidence === "unsure" && "decoration-amber-500/50",
      ]),
    [canSeek, confidence, props.word.is_final, props.marked],
  );

  return (
    <span
      onClick={() => canSeek && props.onClickWord(props.word)}
      className={className}
      data-transcript-word-id={props.word.id}
      data-transcript-word-start-ms={props.word.start_ms}
      data-transcript-word-end-ms={props.word.end_ms}
      data-confidence={confidence ?? undefined}
    >
      {content}
    </span>
  );
});

function useHighlightedContent(
  word: SegmentWord,
  displayText: string,
  segments: HighlightSegment[] | undefined,
  isActive: boolean,
) {
  return useMemo(() => {
    if (!segments) {
      return displayText;
    }

    const baseKey = word.id ?? word.text ?? "word";

    return segments.map((segment, index) =>
      segment.isMatch ? (
        <span
          key={`${baseKey}-match-${index}`}
          className={
            isActive ? "bg-(--search-match-active)" : "bg-(--search-match)"
          }
        >
          {segment.text}
        </span>
      ) : (
        <Fragment key={`${baseKey}-text-${index}`}>{segment.text}</Fragment>
      ),
    );
  }, [displayText, isActive, segments, word.id, word.text]);
}
