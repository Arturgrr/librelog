import { t } from "@lingui/core/macro";

// Native plugins and shared packages report English strings. Map the ones
// users see in normal use to catalog messages; anything unknown is shown as-is.
export function localizeExternalMessage(message: string): string {
  const text = message.trim();
  // Capture's shortcut registration names each shortcut that failed on a line.
  if (text.includes("\n")) {
    return text.split("\n").map(localizeExternalMessage).join("\n");
  }

  switch (text) {
    case "Reading text from the screen needs Tesseract: on Fedora `sudo dnf install tesseract tesseract-langpack-por`, on Debian or Ubuntu `sudo apt install tesseract-ocr tesseract-ocr-por`.":
      return t`Reading text from the screen needs Tesseract: on Fedora \`sudo dnf install tesseract tesseract-langpack-por\`, on Debian or Ubuntu \`sudo apt install tesseract-ocr tesseract-ocr-por\`.`;
    case "The import was stopped.":
      return t`The import was stopped.`;
    case "The backup was stopped.":
      return t`The backup was stopped.`;
    case "This is not a Librelog backup.":
      return t`This is not a Librelog backup.`;
    case "Another restore is running. Wait for it to finish.":
      return t`Another restore is running. Wait for it to finish.`;
    case "The folder that holds the notes is unknown.":
      return t`The folder that holds the notes is unknown.`;
    case "Another backup, restore or import is running. Wait for it to finish.":
      return t`Another backup, restore or import is running. Wait for it to finish.`;
    case "Choose what to import again.":
      return t`Choose what to import again.`;
    case "There is no text in this file. A scanned document needs its text recognized first.":
      return t`There is no text in this file. A scanned document needs its text recognized first.`;
    case "This file is too large.":
      return t`This file is too large.`;
    case "This kind of file can't be imported.":
      return t`This kind of file can't be imported.`;
    case "Librelog isn't allowed to read Notes. Allow it in System Settings > Privacy & Security > Automation.":
      return t`Librelog isn't allowed to read Notes. Allow it in System Settings > Privacy & Security > Automation.`;
    case "The replay is off. Turn it on in Settings first.":
      return t`The replay is off. Turn it on in Settings first.`;
    case "The replay is still starting, or it stopped.":
      return t`The replay is still starting, or it stopped.`;
    case "There is nothing to save yet.":
      return t`There is nothing to save yet.`;
    case "No screen was shared, so the replay is not running.":
      return t`No screen was shared, so the replay is not running.`;
    case "The desktop stopped sharing the screen.":
      return t`The desktop stopped sharing the screen.`;
    case "Librelog isn't allowed to record the screen.":
      return t`Librelog isn't allowed to record the screen.`;
    case "This version of Windows can't capture the screen.":
      return t`This version of Windows can't capture the screen.`;
    case "Windows didn't start capturing the screen.":
      return t`Windows didn't start capturing the screen.`;
    case "The screen can't be captured.":
      return t`The screen can't be captured.`;
    case "Windows has no language that can read text from pictures. Add one in Settings > Time & language > Language & region.":
      return t`Windows has no language that can read text from pictures. Add one in Settings > Time & language > Language & region.`;
    case "Enable Librelog in System Settings > Privacy & Security > Accessibility to insert dictation into other apps.":
      return t`Enable Librelog in System Settings > Privacy & Security > Accessibility to insert dictation into other apps.`;
    case "Dictation is unavailable in password fields and while Secure Keyboard Entry is on.":
      return t`Dictation is unavailable in password fields and while Secure Keyboard Entry is on.`;
    case "Dictation is unavailable in password fields and while Secure Keyboard Entry is on. Copy your last dictation from Settings > Dictation.":
      return t`Dictation is unavailable in password fields and while Secure Keyboard Entry is on. Copy your last dictation from Settings > Dictation.`;
    case "Focus an editable text field in an application with accessibility enabled. Password fields are excluded.":
      return t`Focus an editable text field in an application with accessibility enabled. Password fields are excluded.`;
    case "Focus an editable text field before dictating.":
      return t`Focus an editable text field before dictating.`;
    case "Finding the focused field timed out. Enable accessibility in the target app.":
      return t`Finding the focused field timed out. Enable accessibility in the target app.`;
    case "The focused text field changed. Copy your last dictation from Settings > Dictation.":
    case "The focused field changed. Copy your last dictation from Settings > Dictation.":
      return t`The focused text field changed. Copy your last dictation from Settings > Dictation.`;
    case "Could not insert text. Copy your last dictation from Settings > Dictation.":
    case "This app could not insert text. Copy your last dictation from Settings > Dictation.":
      return t`Could not insert text. Copy your last dictation from Settings > Dictation.`;
    case "Could not preserve the clipboard. Copy your last dictation from Settings > Dictation.":
      return t`Could not preserve the clipboard. Copy your last dictation from Settings > Dictation.`;
    case "Could not prepare dictation for insertion.":
      return t`Could not prepare dictation for insertion.`;
    case "Clear the text selection before dictating, or copy your last dictation to replace it.":
      return t`Clear the text selection before dictating, or copy your last dictation to replace it.`;
    case "Dictation is unavailable in password fields.":
      return t`Dictation is unavailable in password fields.`;
    case "Your dictation is on the clipboard. Press Control+V to paste it.":
      return t`Your dictation is on the clipboard. Press Control+V to paste it.`;
    case "Your dictation is on the clipboard. Press Control+Shift+V to paste it.":
      return t`Your dictation is on the clipboard. Press Control+Shift+V to paste it.`;
    case "Could not put your dictation on the clipboard. Copy your last dictation from Settings > Dictation.":
      return t`Could not put your dictation on the clipboard. Copy your last dictation from Settings > Dictation.`;
    case "This field does not expose whether it is editable. Copy your last dictation from Settings > Dictation.":
      return t`This field does not expose whether it is editable. Copy your last dictation from Settings > Dictation.`;
    case "This text field does not expose an accessibility identity.":
      return t`This text field does not expose an accessibility identity.`;
    case "Release the shortcut keys before inserting text. Copy your last dictation from Settings > Dictation.":
      return t`Release the shortcut keys before inserting text. Copy your last dictation from Settings > Dictation.`;
    case "Windows could not insert the entire dictation. Check the field before copying your last dictation from Settings > Dictation. Elevated apps may block text insertion.":
      return t`Windows could not insert the entire dictation. Check the field before copying your last dictation from Settings > Dictation. Elevated apps may block text insertion.`;
    case "Windows blocked the dictation, so nothing was inserted. Elevated apps may block text insertion. Copy your last dictation from Settings > Dictation.":
      return t`Windows blocked the dictation, so nothing was inserted. Elevated apps may block text insertion. Copy your last dictation from Settings > Dictation.`;
    case "The app may not have inserted all of the dictation. Check the field, or copy your last dictation from Settings > Dictation.":
      return t`The app may not have inserted all of the dictation. Check the field, or copy your last dictation from Settings > Dictation.`;
    case "The text before the cursor is no longer your last dictation, so nothing was erased.":
      return t`The text before the cursor is no longer your last dictation, so nothing was erased.`;
    case "Librelog can't read this field, so it can't check what it would erase.":
      return t`Librelog can't read this field, so it can't check what it would erase.`;
    case "No app with that name was found.":
      return t`No app with that name was found.`;
    case "Opening apps by voice isn't available on Windows yet.":
      return t`Opening apps by voice isn't available on Windows yet.`;
    case "The selected text changed before the edit was ready. It was left unchanged.":
      return t`The selected text changed before the edit was ready. It was left unchanged.`;
    case "Dictation text is empty":
      return t`The dictation is empty, so nothing was inserted.`;
    case "This dictation is too long to insert. Copy your last dictation from Settings > Dictation.":
      return t`This dictation is too long to insert. Copy your last dictation from Settings > Dictation.`;
    case "This dictation is too long to type. Copy your last dictation from Settings > Dictation.":
      return t`This dictation is too long to type. Copy your last dictation from Settings > Dictation.`;
    case "Dictation text contains an unsupported NUL character":
      return t`The dictation contains a character that cannot be inserted.`;
    case "microphone capture failed: the microphone stopped":
      return t`The microphone stopped before anything was recorded.`;
    case "voice recording is already active":
      return t`Voice recording is already active.`;
    case "voice recording is not active":
    case "unknown voice recording":
      return t`Voice recording is not active.`;
    case "not supported on this platform":
      return t`Not supported on this platform.`;
    case "Global shortcuts are unavailable in this desktop session.":
      return t`Global shortcuts are unavailable in this desktop session.`;
    case "Choose a shortcut with Control, Alt, Shift, or Command.":
      return t`Choose a shortcut with Control, Alt, Shift, or Command.`;
    case "Double-tap shortcuts are only available on macOS.":
      return t`Double-tap shortcuts are only available on macOS.`;
    case "Your desktop can't take this shortcut. A left or right modifier works alone; with other modifiers or a mouse button, choose either side.":
      return t`Your desktop can't take this shortcut. A left or right modifier works alone; with other modifiers or a mouse button, choose either side.`;
    case "On Wayland, this shortcut needs Ctrl, Alt or Super.":
      return t`On Wayland, this shortcut needs Ctrl, Alt or Super.`;
    case "This build has no local speech engine.":
      return t`This build has no local speech engine.`;
    case "Autocomplete only uses a model that runs on this computer.":
      return t`Autocomplete only uses a model that runs on this computer.`;
    case "The model's answer couldn't be read.":
      return t`The model's answer couldn't be read.`;
    case "Wayland shortcuts need a key with modifiers. Modifiers alone, left or right modifiers and mouse buttons aren't available there.":
      return t`Wayland shortcuts need a key with modifiers. Modifiers alone, left or right modifiers and mouse buttons aren't available there.`;
    case "Fn shortcuts are only available on macOS.":
      return t`Fn shortcuts are only available on macOS.`;
    case "Caps Lock dictation is only available on macOS.":
      return t`Caps Lock dictation is only available on macOS.`;
    case "Windows shortcuts can use the middle and side mouse buttons (3 to 5).":
      return t`Windows shortcuts can use the middle and side mouse buttons (3 to 5).`;
    case "Left and right clicks can't be shortcuts. Choose another mouse button.":
      return t`Left and right clicks can't be shortcuts. Choose another mouse button.`;
    case "Left or right modifiers work alone or with a mouse button. Choose a key with modifiers of either side.":
      return t`Left or right modifiers work alone or with a mouse button. Choose a key with modifiers of either side.`;
    case "This shortcut can't be used. Choose another one.":
      return t`This shortcut can't be used. Choose another one.`;
    case "Another app already uses this mouse button.":
      return t`Another app already uses this mouse button.`;
    case "Escape is reserved for cancelling dictation. Choose another key.":
      return t`Escape is reserved for cancelling dictation. Choose another key.`;
    case "This shortcut already starts dictation. Choose another one.":
      return t`This shortcut already starts dictation. Choose another one.`;
    case "This shortcut already pastes the last dictation. Choose another one.":
      return t`This shortcut already pastes the last dictation. Choose another one.`;
    case "This shortcut already switches the dictation preset. Choose another one.":
      return t`This shortcut already switches the dictation preset. Choose another one.`;
    case "This shortcut is already used by Show. Choose another one.":
      return t`This shortcut is already used by Show. Choose another one.`;
    case "This shortcut is already used by another Librelog shortcut. Choose another one.":
      return t`This shortcut is already used by another Librelog shortcut. Choose another one.`;
    case "Show is only available in the macOS app.":
      return t`Show is only available in the macOS app.`;
    case "Screen Recording is not allowed for Librelog.":
      return t`Screen Recording is not allowed for Librelog.`;
    case "Capture is only available in the macOS app.":
      return t`Screenshots and recordings are only available in the macOS app.`;
    case "A capture is already running.":
      return t`A screenshot or recording is already in progress.`;
    case "No recording is running.":
      return t`No recording is running.`;
    case "This capture is no longer in the list.":
      return t`This capture is no longer in the list.`;
    case "Only screenshots can be edited.":
      return t`Only screenshots can be edited.`;
    case "The destination must be an absolute file path.":
      return t`Choose a folder and a file name to save to.`;
    case "Replacing the macOS screenshot shortcuts is only available on macOS.":
      return t`Replacing the macOS screenshot shortcuts is only available on macOS.`;
    case "That file is a recording in your captures. Choose another name.":
      return t`That file is a recording in your captures. Choose another name.`;
    case "The Downloads folder could not be found.":
      return t`The Downloads folder could not be found.`;
    case "The macOS shortcut settings are not a dictionary.":
    case "The saved macOS shortcut settings cannot be read.":
      return t`The macOS shortcut settings could not be read.`;
    case "This shortcut is already used by Screenshots. Choose another one.":
      return t`This shortcut is already used by Screenshots. Choose another one.`;
    case "An annotation is already starting.":
    case "An annotation is already recording.":
    case "An annotation is already finishing.":
      return t`An annotation is already in progress.`;
    case "No annotation is recording.":
      return t`No annotation is recording.`;
    case "This annotation is no longer waiting to be finished.":
      return t`This annotation is no longer waiting to be finished.`;
    case "Transcription stopped.":
      return t`Transcription stopped.`;
    case "Batch transcription did not include the current recording.":
      return t`Batch transcription did not include the current recording.`;
    case "The new transcription returned much less text. Your saved transcript and recording were kept. Try transcribing again.":
      return t`The new transcription returned much less text. Your saved transcript and recording were kept. Try transcribing again.`;
    case "No speech was detected in the audio.":
      return t`No speech was detected in the audio.`;
    case "Local transcription is busy with another recording. Try again when it finishes.":
      return t`Local transcription is busy with another recording. Try again when it finishes.`;
    case "The AI model is overloaded right now. Wait a moment, then retry.":
      return t`The AI model is overloaded right now. Wait a moment, then retry.`;
    case "Images must be 8 MB or smaller.":
      return t`Images must be 8 MB or smaller.`;
    case "This image would make the chat draft too large. Remove another image and try again.":
      return t`This image would make the chat draft too large. Remove another image and try again.`;
  }

  const detail = (prefix: string) =>
    text.startsWith(prefix) ? text.slice(prefix.length) : null;

  const captureMessage = localizeCaptureMessage(text);
  if (captureMessage !== null) return captureMessage;

  const secure =
    /^Dictation is unavailable in password fields and while Secure Keyboard Entry is on in (.+?)\.( Copy your last dictation from Settings > Dictation\.)?$/.exec(
      text,
    );
  if (secure) {
    const app = secure[1];
    return secure[2]
      ? t`Dictation is unavailable in password fields and while Secure Keyboard Entry is on in ${app}. Copy your last dictation from Settings > Dictation.`
      : t`Dictation is unavailable in password fields and while Secure Keyboard Entry is on in ${app}.`;
  }
  if (text === "the microphone is held in exclusive mode by another app")
    return t`Another app is using the microphone in exclusive mode. Close it, or turn off "Allow applications to take exclusive control of this device" in the microphone's properties in Windows Sound settings.`;
  let rest = detail(
    "the microphone is held in exclusive mode by another app: ",
  );
  if (rest !== null)
    return t`${rest} is using the microphone in exclusive mode. Close it, or turn off "Allow applications to take exclusive control of this device" in the microphone's properties in Windows Sound settings.`;
  rest = detail("microphone capture failed: ");
  if (rest !== null) return t`Microphone capture failed: ${rest}`;
  rest = detail("voice recording failed: ");
  if (rest !== null) return t`Voice recording failed: ${rest}`;
  rest = detail("voice recording task failed: ");
  if (rest !== null) return t`Voice recording failed: ${rest}`;
  rest = detail(
    "Could not register dictation shortcut. It may be used by another app: ",
  );
  if (rest !== null)
    return t`Could not register dictation shortcut. It may be used by another app: ${rest}`;
  rest = detail(
    "Could not register the paste last dictation shortcut. It may be used by another app: ",
  );
  if (rest !== null)
    return t`Could not register the paste last dictation shortcut. It may be used by another app: ${rest}`;
  rest = detail(
    "Could not register the meeting shortcut. It may be used by another app: ",
  );
  if (rest !== null)
    return t`Could not register the meeting shortcut. It may be used by another app: ${rest}`;
  rest = detail("Could not capture the screen: ");
  if (rest !== null) return t`Could not capture the screen: ${rest}`;
  rest = detail("Could not write the capture: ");
  if (rest !== null) return t`Could not write the capture: ${rest}`;
  rest = detail("The edited picture is not a usable PNG: ");
  if (rest !== null) return t`The edited picture is not a usable PNG: ${rest}`;
  rest = detail("Could not change the macOS screenshot shortcuts: ");
  if (rest !== null) {
    const reason = localizeExternalMessage(rest);
    return t`Could not change the macOS screenshot shortcuts: ${reason}`;
  }
  rest = detail("Could not read the macOS shortcut settings: ");
  if (rest !== null)
    return t`Could not read the macOS shortcut settings: ${rest}`;
  rest = detail("Could not keep the macOS shortcut settings: ");
  if (rest !== null)
    return t`Could not keep the macOS shortcut settings: ${rest}`;
  rest = detail("The folder must be an absolute path: ");
  if (rest !== null) return t`The folder must be an absolute path: ${rest}`;
  for (const [name, label] of [
    ["capture area", t`Capture area`],
    ["capture full screen", t`Capture full screen`],
    ["capture window", t`Capture window`],
    ["record video", t`Record screen`],
    ["record GIF", t`Record GIF`],
  ]) {
    rest = detail(`Could not register the ${name} shortcut. `);
    if (rest === null) continue;
    const reason = localizeExternalMessage(rest);
    return t`Could not register the ${label} shortcut. ${reason}`;
  }
  rest = detail("Invalid dictation shortcut: ");
  if (rest !== null) return t`Invalid dictation shortcut: ${rest}`;
  rest = detail("dictation indicator failed: ");
  if (rest !== null)
    return t`Could not show the dictation indicator. Please try again.`;

  return message;
}

// Capture's messages that carry paths and a reason in the middle of a sentence.
function localizeCaptureMessage(text: string): string | null {
  let match =
    /^The recording could not be finished \((.*)\)\. What was recorded is kept at (.*), and Librelog adds it to your captures later\.$/su.exec(
      text,
    );
  if (match) {
    const [, reason, path] = match;
    return t`The recording could not be finished (${reason}). What was recorded is kept at ${path}, and Librelog adds it to your captures later.`;
  }
  match =
    /^Could not save the capture in (.*?): (.*)\. It was kept at (.*)\.$/su.exec(
      text,
    );
  if (match) {
    const [, dir, reason, path] = match;
    return t`Could not save the capture in ${dir}: ${reason}. It was kept at ${path}.`;
  }
  match =
    /^Could not make the GIF, so the recording was kept as a movie at (.*?): (.*)$/su.exec(
      text,
    );
  if (match) {
    const [, path, reason] = match;
    return t`Could not make the GIF, so the recording was kept as a movie at ${path}: ${reason}`;
  }
  match =
    /^This version of (.*) keeps its history in a way Librelog can't read yet\.$/u.exec(
      text,
    );
  if (match) {
    const [, app] = match;
    return t`This version of ${app} keeps its history in a way Librelog can't read yet.`;
  }
  match = /^Nothing from (.*) was found on this computer\.$/u.exec(text);
  if (match) {
    const [, app] = match;
    return t`Nothing from ${app} was found on this computer.`;
  }
  match = /^Librelog cannot save captures in (.*?): (.*)$/su.exec(text);
  if (match) {
    const [, dir, reason] = match;
    return t`Librelog cannot save captures in ${dir}: ${reason}`;
  }
  match = /^The backup is incomplete or damaged: (.*)$/su.exec(text);
  if (match) {
    const [, reason] = match;
    return t`The backup is incomplete or damaged: ${reason}`;
  }
  match = /^This file is damaged: (.*)$/su.exec(text);
  if (match) {
    const [, reason] = match;
    return t`This file is damaged: ${reason}`;
  }
  match =
    /^This backup was made by a newer version of Librelog \(format \d+; this version reads up to \d+\)\. Update Librelog to restore it\.$/su.exec(
      text,
    );
  if (match) {
    return t`This backup was made by a newer version of Librelog. Update Librelog to restore it.`;
  }
  match = /^There is not enough free space: (.*?) needed, (.*?) free\.$/su.exec(
    text,
  );
  if (match) {
    const [, needed, free] = match;
    return t`There is not enough free space: ${needed} needed, ${free} free.`;
  }
  match = /^Nothing from (.*?) was found on this computer\.$/su.exec(text);
  if (match) {
    const [, app] = match;
    return t`Nothing from ${app} was found on this computer.`;
  }
  match =
    /^This version of (.*?) keeps its history in a way Librelog can't read yet\.$/su.exec(
      text,
    );
  if (match) {
    const [, app] = match;
    return t`This version of ${app} keeps its history in a way Librelog can't read yet.`;
  }
  match = /^(Granola|Fireflies) did not accept the API key\.$/su.exec(text);
  if (match) {
    const [, service] = match;
    return t`${service} did not accept the API key.`;
  }
  match =
    /^(Granola|Fireflies) is limiting how much can be read right now\. Try again later\.$/su.exec(
      text,
    );
  if (match) {
    const [, service] = match;
    return t`${service} is limiting how much can be read right now. Try again later.`;
  }
  match = /^(Granola|Fireflies) could not be reached: (.*)$/su.exec(text);
  if (match) {
    const [, service, reason] = match;
    return t`${service} could not be reached: ${reason}`;
  }
  match = /^(Granola|Fireflies) answered with an error: (.*)$/su.exec(text);
  if (match) {
    const [, service, reason] = match;
    return t`${service} answered with an error: ${reason}`;
  }
  match = /^The capture was kept at (.*?), but (.*)$/su.exec(text);
  if (match) {
    const [, path, reason] = match;
    const problem = localizeExternalMessage(reason);
    return t`The capture was kept at ${path}, but ${problem}`;
  }
  return null;
}

// The native transcript renderer labels unnamed voices in English.
export function localizeSpeakerLabel(label: string): string {
  if (label === "You") return t`You`;
  const ownName = /^(.+) \(you\)$/.exec(label)?.[1];
  if (ownName) return t`${ownName} (you)`;

  const speakerNumber = /^Speaker (\d+)$/.exec(label)?.[1];
  if (speakerNumber) return t`Speaker ${speakerNumber}`;

  return label;
}

// Permission guidance names a System Settings pane in English.
export function localizeSettingsPane(title: string | null | undefined): string {
  if (title === "Accessibility") return t`Accessibility`;
  return title ?? t`Privacy`;
}
