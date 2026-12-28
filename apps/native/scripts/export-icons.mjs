// Writes the icons the native app shows to assets/icons, from the same set the
// current app uses. Run it after `pnpm install`: node apps/native/scripts/export-icons.mjs
import { mkdirSync, writeFileSync } from "node:fs";

import * as icons from "../../../packages/ui/node_modules/@hugeicons/core-free-icons/dist/esm/index.js";

const names = [
  "ArrowDown01Icon",
  "ArrowLeft01Icon",
  "ArrowRight01Icon",
  "ArrowUpDownIcon",
  "Building03Icon",
  "Calendar03Icon",
  "Camera01Icon",
  "CheckIcon",
  "CircleMinusIcon",
  "CodeIcon",
  "FileTextIcon",
  "Folder01Icon",
  "Heading01Icon",
  "Heading02Icon",
  "Heading03Icon",
  "HighlighterIcon",
  "LeftToRightListBulletIcon",
  "LeftToRightListNumberIcon",
  "LinkIcon",
  "Linkedin01Icon",
  "ListChecksIcon",
  "LockPasswordIcon",
  "Mail01Icon",
  "MinusIcon",
  "MoonIcon",
  "MoreHorizontalIcon",
  "NoteEditIcon",
  "NoteIcon",
  "PencilEdit01Icon",
  "PinIcon",
  "PlusIcon",
  "QuotesIcon",
  "Search01Icon",
  "SidebarLeftIcon",
  "Sun01Icon",
  "TableIcon",
  "TextBoldIcon",
  "TextIcon",
  "TextItalicIcon",
  "TextStrikethroughIcon",
  "TextUnderlineIcon",
  "TrashIcon",
  "UserIcon",
  "UsersIcon",
  "ViewSidebarLeftIcon",
  "XIcon",
];

const escape = (value) =>
  String(value)
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;");

const attribute = ([key, value]) =>
  `${key.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)}="${escape(value)}"`;

const target = new URL("../assets/icons/", import.meta.url);
mkdirSync(target, { recursive: true });
for (const name of names) {
  const shapes = icons[name]
    .map(
      ([tag, attributes]) =>
        `<${tag} ${Object.entries(attributes)
          .filter(([key]) => key !== "key")
          .map(attribute)
          .join(" ")} />`,
    )
    .join("");
  writeFileSync(
    new URL(`${name}.svg`, target),
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${shapes}</svg>\n`,
  );
}
