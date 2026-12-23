// The autocomplete suggestion's page on Windows and Linux
// (`autocomplete.html`): one line in a transparent, click-through window the
// dictation plugin places under the caret, or at the display's foot.

import { listen } from "@tauri-apps/api/event";

const plate = document.querySelector<HTMLElement>("#plate")!;
const text = document.querySelector<HTMLElement>("#text")!;
const key = document.querySelector<HTMLElement>("#key")!;

void listen<{ text: string; key: string; at_caret: boolean }>(
  "autocomplete:suggestion",
  ({ payload }) => {
    text.textContent = payload.text;
    key.textContent = payload.key;
    key.hidden = !payload.key;
    document.body.classList.toggle("centered", !payload.at_caret);
    plate.hidden = false;
  },
);
