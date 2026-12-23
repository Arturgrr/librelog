import { Trans } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";

import { commands as dictation } from "@anlg/plugin-dictation";

/**
 * Names the app holding macOS's Secure Keyboard Entry while it is on: until
 * it lets go, dictation can't type into it.
 */
export function SecureInputNotice() {
  const holder = useQuery({
    queryKey: ["secure-input-holder"],
    queryFn: () => dictation.secureInputHolder(),
    refetchInterval: 3_000,
  });
  if (!holder.data) return null;
  const app = holder.data;
  return (
    <p role="status" className="rounded-md border px-3 py-2 text-xs">
      <Trans>
        {app} has Secure Keyboard Entry on. Your shortcuts still work, but
        dictation can't type into it until you close it or turn it off there.
        Terminals turn it off from their app menu; password fields turn it off
        once you leave them.
      </Trans>
    </p>
  );
}
