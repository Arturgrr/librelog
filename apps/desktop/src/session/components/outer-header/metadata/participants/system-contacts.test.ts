import { describe, expect, it } from "vitest";

import { newSystemContacts, organizationNamed } from "./system-contacts";

const person = (name: string, email: string) => ({
  name,
  email,
  organization: "",
  jobTitle: "",
});

describe("newSystemContacts", () => {
  it("leaves out people already saved, by email or else by name", () => {
    const saved = [
      { name: "Ada Lovelace", email: "ADA@example.com" },
      { name: "Grace Hopper", email: "" },
    ];
    expect(
      newSystemContacts(
        [
          person("Ada L.", "ada@example.com"),
          person("grace hopper", ""),
          person("Grace Hopper", "grace@example.com"),
        ],
        saved,
      ).map((contact) => contact.email),
    ).toEqual(["grace@example.com"]);
  });
});

describe("organizationNamed", () => {
  it("finds a saved organization ignoring case and spacing", () => {
    const saved = [{ id: "org-1", name: "Acme Inc" }];
    expect(organizationNamed(" acme inc ", saved)).toBe("org-1");
    expect(organizationNamed("Globex", saved)).toBeUndefined();
    expect(organizationNamed("", saved)).toBeUndefined();
  });
});
