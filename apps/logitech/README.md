# Librelog for Logitech devices

A Logi Options+ plugin that puts Librelog on the keys of devices such as the MX Creative Keypad and on the Actions Ring. It asks the running app through its [local API](../../docs/reference/transcription-api.mdx), so turn on **Settings → Agents and integrations → Local transcription API** in Librelog.

Keys: start or stop dictation, discard it, start or stop recording a meeting, pause it, mute your microphone in it, start or stop an annotation, new note, show Librelog. A key shows what pressing it does now.

## Build

You need the [.NET 10 SDK](https://dotnet.microsoft.com/download) and Logitech's packaging tool:

```bash
dotnet tool install --global LogiPluginTool
cd apps/logitech/src
dotnet build -c Release
logiplugintool pack ../bin/Release ../Librelog.lplug4
logiplugintool verify ../Librelog.lplug4
```

## Install

Double-click `Librelog.lplug4` on a computer with Logi Options+ (Logi Plugin Service 6.4 or newer), then drag Librelog's actions to your keys. The plugin is not in the Logitech Marketplace.

A debug build (`dotnet build`) links itself into Logi Plugin Service instead, when it is installed.
