import { AnimatePresence, motion } from "motion/react";
import { useRef } from "react";

import { cn } from "@anlg/utils";

import { useHiddenWhileTyping } from "./hide-while-typing";
import { setSessionFabSelectionHost } from "./selection-slot";

import { ChatCTA } from "~/shared/chat-cta";
import type { EditorView, Tab } from "~/store/zustand/tabs/schema";

export function FloatingActionButton(_props: {
  allowListening?: boolean;
  audioExists?: boolean;
  currentView: EditorView;
  skipReason?: string | null;
  tab: Extract<Tab, { type: "sessions" }>;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const hidden = useHiddenWhileTyping(ref);
  return (
    <div
      ref={ref}
      className={cn([
        "pointer-events-none absolute bottom-3 left-1/2 z-30 flex w-[min(640px,calc(100cqw_-_2rem))] max-w-[calc(100%-2rem)] -translate-x-1/2 flex-col-reverse items-center",
      ])}
    >
      <div
        className={cn([
          "peer/session-fab relative h-10 w-[min(640px,calc(100cqw_-_2rem))] max-w-full",
          "transition-opacity duration-200 ease-out focus-within:opacity-100 motion-reduce:transition-none",
          hidden
            ? "pointer-events-none opacity-0 focus-within:pointer-events-auto"
            : "pointer-events-auto",
        ])}
      >
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key="chat"
            aria-hidden={false}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.2, ease: "easeOut" }}
            className="visible relative max-w-full transition-transform duration-200 ease-out"
          >
            <ChatCTA />
          </motion.div>
        </AnimatePresence>
      </div>
      <div
        ref={setSessionFabSelectionHost}
        data-session-fab-selection
        className={cn(["pointer-events-auto z-10 mb-2"])}
      />
    </div>
  );
}
