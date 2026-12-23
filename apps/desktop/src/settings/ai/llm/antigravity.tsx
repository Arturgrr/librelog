import { Trans } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";

import {
  antigravityStatusQuery,
  forgetAntigravityCheck,
} from "~/settings/ai/shared/list-antigravity";
import { DetailSection } from "~/settings/ai/shared/provider-detail";

const LINK_CLASS = "underline underline-offset-2 hover:no-underline";

export function AntigravityConnection() {
  const queryClient = useQueryClient();
  const status = useQuery(antigravityStatusQuery);
  const checkAgain = useMutation({
    mutationFn: async () => {
      forgetAntigravityCheck();
      await Promise.all([
        status.refetch(),
        queryClient.invalidateQueries({
          queryKey: ["ai-provider-availability", "llm", "antigravity"],
        }),
      ]);
    },
  });

  return (
    <DetailSection title={<Trans>Connection</Trans>}>
      <div className="flex flex-col items-start gap-3">
        <p role="status" className="text-muted-foreground text-xs">
          {status.data === "ready" ? (
            <Trans>
              Signed in through Antigravity. Librelog never sees that sign-in.
            </Trans>
          ) : status.data === "signedOut" ? (
            <Trans>
              Antigravity is installed but not signed in. Run{" "}
              <code>agy login</code> in a terminal and sign in with the Google
              account that has your plan.
            </Trans>
          ) : status.data === "notInstalled" ? (
            <Trans>
              Install{" "}
              <a
                href="https://antigravity.google/docs/getting-started"
                target="_blank"
                rel="noopener noreferrer"
                className={LINK_CLASS}
              >
                Google’s Antigravity command-line tool
              </a>
              , then run <code>agy login</code> in a terminal.
            </Trans>
          ) : status.data === "unsupported" ? (
            <Trans>
              The App Store version of Librelog can’t start other programs. Use
              the version from the website.
            </Trans>
          ) : status.error ? (
            status.error.message
          ) : (
            <Trans>Checking…</Trans>
          )}
        </p>
        {status.data === "unsupported" ? null : (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={checkAgain.isPending || status.isFetching}
            onClick={() => checkAgain.mutate()}
          >
            <Trans>Check again</Trans>
          </Button>
        )}
      </div>
    </DetailSection>
  );
}
