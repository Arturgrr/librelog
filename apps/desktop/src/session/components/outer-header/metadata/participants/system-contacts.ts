import type { SystemContact } from "@anlg/plugin-contacts";

/**
 * Contacts-app people not yet saved as contacts: one whose email, or name
 * when it has no email, matches a saved contact is that contact.
 */
export function newSystemContacts(
  found: SystemContact[],
  humans: { name: string; email: string }[],
): SystemContact[] {
  const emails = new Set(
    humans.map((human) => human.email.trim().toLowerCase()).filter(Boolean),
  );
  const names = new Set(humans.map((human) => human.name.trim().toLowerCase()));
  return found.filter((contact) =>
    contact.email
      ? !emails.has(contact.email.trim().toLowerCase())
      : !names.has(contact.name.trim().toLowerCase()),
  );
}

/** The saved organization named `name`, ignoring case, if there is one. */
export function organizationNamed(
  name: string,
  organizations: { id: string; name: string }[],
): string | undefined {
  const wanted = name.trim().toLowerCase();
  if (!wanted) return undefined;
  return organizations.find(
    (organization) => organization.name.trim().toLowerCase() === wanted,
  )?.id;
}
