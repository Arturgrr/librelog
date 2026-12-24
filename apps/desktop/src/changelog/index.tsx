import { Trans, useLingui } from "@lingui/react/macro";

import { ChangelogContent } from "@anlg/changelog";
import { commands as openerCommands } from "@anlg/plugin-opener2";
import { X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useChangelogContent } from "./data";

import { useShell } from "~/contexts/shell";
import { StandardContentWrapper } from "~/shared/main";
import { type Tab, useTabs } from "~/store/zustand/tabs";

export function TabContentChangelog({
  tab,
}: {
  tab: Extract<Tab, { type: "changelog" }>;
}) {
  const { current } = tab.state;
  const { chat } = useShell();
  const close = useTabs((state) => state.close);

  useMountEffect(() => {
    if (chat.mode !== "FloatingClosed") {
      chat.sendEvent({ type: "CLOSE" });
    }
  });

  const { content, loading } = useChangelogContent(current);

  return (
    <StandardContentWrapper>
      <div className="flex h-full flex-col">
        <div data-tauri-drag-region className="shrink-0 pr-1 pl-3">
          <ChangelogHeader version={current} onClose={() => close(tab)} />
        </div>

        <div className="relative mt-2 min-h-0 flex-1 overflow-hidden">
          <div className="scroll-fade-y h-full overflow-y-auto px-3 pb-4">
            <ChangelogBody content={content} loading={loading} />
          </div>
        </div>
      </div>
    </StandardContentWrapper>
  );
}

function ExternalLink({
  href,
  children,
}: {
  href: string;
  children: React.ReactNode;
}) {
  return (
    <a
      className="text-foreground decoration-border-strong hover:decoration-foreground underline underline-offset-2"
      href={href}
      onClick={(e) => {
        e.preventDefault();
        void openerCommands.openUrl(href, null);
      }}
    >
      {children}
    </a>
  );
}

export function ChangelogBody({
  content,
  loading,
}: {
  content: string | null;
  loading: boolean;
}) {
  if (loading) {
    return (
      <p className="text-muted-foreground">
        <Trans>Loading...</Trans>
      </p>
    );
  }

  if (content) {
    return (
      <ChangelogContent
        content={content}
        components={{
          a: ({
            href,
            children,
          }: {
            href?: string;
            children?: React.ReactNode;
          }) =>
            href ? (
              <ExternalLink href={href}>{children}</ExternalLink>
            ) : (
              <>{children}</>
            ),
          // Release-note images are hosted remotely; the app stays offline.
          img: () => null,
        }}
      />
    );
  }

  return (
    <p className="text-muted-foreground">
      <Trans>No changelog available for this version.</Trans>
    </p>
  );
}

function ChangelogHeader({
  version,
  onClose,
}: {
  version: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  return (
    <div
      data-tauri-drag-region
      className="flex h-12 w-full items-center justify-between gap-2"
    >
      <h1 className="text-foreground pointer-events-none truncate text-xl font-semibold">
        <Trans>What's new in {version}?</Trans>
      </h1>
      <div className="flex shrink-0 items-center pr-1">
        <Button
          size="icon"
          variant="ghost"
          data-tauri-drag-region="false"
          className="text-muted-foreground hover:text-foreground"
          aria-label={t`Close changelog`}
          title={t`Close`}
          onClick={onClose}
        >
          <X size={16} />
        </Button>
      </div>
    </div>
  );
}
