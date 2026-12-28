// Writes the icons the native app shows to assets/icons, from the same set the
// current app uses. Run it after `pnpm install`: node apps/native/scripts/export-icons.mjs
import { mkdirSync, writeFileSync } from "node:fs";

import * as icons from "../../../packages/ui/node_modules/@hugeicons/core-free-icons/dist/esm/index.js";

const names = [
  "Airplane01Icon",
  "AlertCircleIcon",
  "ArrowDown01Icon",
  "ArrowDown02Icon",
  "ArrowLeft01Icon",
  "ArrowRight01Icon",
  "ArrowUp02Icon",
  "ArrowUpDownIcon",
  "AudioWaveformIcon",
  "BalanceScaleIcon",
  "BankIcon",
  "BellIcon",
  "BookOpen01Icon",
  "BrainIcon",
  "Briefcase01Icon",
  "Bug01Icon",
  "Building03Icon",
  "Calendar03Icon",
  "Camera01Icon",
  "Cancel01Icon",
  "ChartBarBigIcon",
  "ChartLineData01Icon",
  "CheckIcon",
  "CircleMinusIcon",
  "Clock01Icon",
  "CloudIcon",
  "CodeIcon",
  "Coffee01Icon",
  "CompassIcon",
  "CopyIcon",
  "CreditCardIcon",
  "CrownIcon",
  "DatabaseIcon",
  "DollarSignIcon",
  "Download01Icon",
  "ExternalLinkIcon",
  "File01Icon",
  "FileSpreadsheetIcon",
  "FileTextIcon",
  "FilterIcon",
  "FireIcon",
  "Flag01Icon",
  "Folder01Icon",
  "GlobeIcon",
  "GraduationCapIcon",
  "GripVerticalIcon",
  "HammerIcon",
  "HandshakeIcon",
  "Heading01Icon",
  "Heading02Icon",
  "Heading03Icon",
  "HeadphonesIcon",
  "HeartIcon",
  "HighlighterIcon",
  "House01Icon",
  "Image01Icon",
  "KanbanIcon",
  "Key01Icon",
  "Leaf01Icon",
  "LeftToRightListBulletIcon",
  "LeftToRightListNumberIcon",
  "LightbulbIcon",
  "LinkIcon",
  "Linkedin01Icon",
  "ListChecksIcon",
  "LockKeyholeOpenIcon",
  "LockPasswordIcon",
  "Mail01Icon",
  "MapIcon",
  "Megaphone01Icon",
  "MessageCircleIcon",
  "MessageMultiple01Icon",
  "Mic01Icon",
  "MicOff01Icon",
  "MinusIcon",
  "MoonIcon",
  "MoreHorizontalIcon",
  "MusicNote01Icon",
  "NoteEditIcon",
  "NoteIcon",
  "NotebookIcon",
  "PackageIcon",
  "PaletteIcon",
  "PaperclipIcon",
  "PauseIcon",
  "PencilEdit01Icon",
  "PencilLineIcon",
  "PhoneIcon",
  "PieChartIcon",
  "PinIcon",
  "PlayIcon",
  "PlusIcon",
  "Presentation01Icon",
  "Pulse01Icon",
  "PuzzleIcon",
  "QuotesIcon",
  "RocketIcon",
  "RotateCcwIcon",
  "Search01Icon",
  "Settings02Icon",
  "ShieldCheckIcon",
  "ShoppingBag01Icon",
  "SidebarLeftIcon",
  "SignpostIcon",
  "SparkleIcon",
  "SquareIcon",
  "StarIcon",
  "StethoscopeIcon",
  "Sun01Icon",
  "TableIcon",
  "Target01Icon",
  "Task01Icon",
  "TextBoldIcon",
  "TextIcon",
  "TextItalicIcon",
  "TextStrikethroughIcon",
  "TextUnderlineIcon",
  "TrashIcon",
  "TrendingUpIcon",
  "TrophyIcon",
  "Upload01Icon",
  "UserIcon",
  "UserSearch01Icon",
  "UsersIcon",
  "Video01Icon",
  "ViewSidebarLeftIcon",
  "Wrench01Icon",
  "XIcon",
  "ZapIcon",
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
