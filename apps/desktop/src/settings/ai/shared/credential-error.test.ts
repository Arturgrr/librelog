import { i18n } from "@lingui/core";
import { beforeAll, describe, expect, it } from "vitest";

import { ProviderCredentialError } from "@anlg/provider-validation";

import { providerCredentialErrorMessage } from "./credential-error";

import { messages as en } from "~/i18n/locales/en/messages";

beforeAll(() => {
  i18n.load("en", en);
  i18n.activate("en");
});

describe("providerCredentialErrorMessage", () => {
  it("points a missing endpoint at the provider's expected base URL", () => {
    const error = new ProviderCredentialError("base_url_not_found");

    expect(
      providerCredentialErrorMessage(error, {
        displayName: "Anthropic",
        baseUrl: "https://api.anthropic.com/v1",
      }),
    ).toBe(
      "Nothing answered at this base URL. For Anthropic it’s https://api.anthropic.com/v1.",
    );
    expect(
      providerCredentialErrorMessage(new ProviderCredentialError("network"), {
        displayName: "Anthropic",
        baseUrl: "https://api.anthropic.com/v1",
      }),
    ).toBe("Couldn’t verify this key. Check your connection and try again.");
  });
});
