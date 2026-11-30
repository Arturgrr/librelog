import { t } from "@lingui/core/macro";

import { ProviderCredentialError } from "@anlg/provider-validation";

import { localizeExternalMessage } from "~/i18n/external-messages";

export function providerCredentialErrorMessage(
  error: Error,
  provider: { displayName: string; baseUrl?: string },
): string {
  if (!(error instanceof ProviderCredentialError)) {
    return localizeExternalMessage(error.message);
  }

  switch (error.code) {
    case "invalid_api_key":
      return t`Enter a valid API key.`;
    case "invalid_base_url":
      return t`Enter a valid base URL.`;
    case "base_url_has_credentials":
      return t`Enter a base URL without credentials or query parameters.`;
    case "insecure_base_url":
      return t`Use HTTPS for provider credentials.`;
    case "key_rejected":
      return t`The provider rejected this key or its permissions. Check the key and try again.`;
    case "rate_limited":
      return t`The provider is rate limiting verification. Try again shortly.`;
    case "base_url_not_found": {
      const name = provider.displayName;
      const expected = provider.baseUrl;
      return expected
        ? t`Nothing answered at this base URL. For ${name} it’s ${expected}.`
        : t`Nothing answered at this base URL. Check that it’s the provider’s API base URL.`;
    }
    case "provider_error":
      return t`The provider couldn’t check this key right now. Try again shortly.`;
    case "unconfirmed":
      return t`The provider did not confirm this key. Check the key and connection.`;
    case "verification_unsupported":
      return t`This endpoint doesn’t support API key verification. Use an authenticated model-list endpoint.`;
    case "network":
      return t`Couldn’t verify this key. Check your connection and try again.`;
  }
}
