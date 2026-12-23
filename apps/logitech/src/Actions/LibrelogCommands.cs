namespace Loupedeck.LibrelogPlugin
{
    /// <summary>One key action for each thing Librelog does on request.</summary>
    public class LibrelogCommands : PluginDynamicCommand
    {
        private sealed record Key(String Id, String Name, String Group, String Path, Boolean Named, Func<LibrelogState, String?> Active);

        private static readonly Key[] Keys =
        [
            new("dictation-toggle", "Start or stop dictation", "Dictation", "/v1/dictation/toggle", false, state => state.Dictating ? "Stop dictation" : null),
            new("dictation-cancel", "Discard dictation", "Dictation", "/v1/dictation/cancel", false, _ => null),
            new("meeting-toggle", "Start or stop recording a meeting", "Meeting", "/v1/meeting/toggle", true, state => state.Recording ? "Stop recording" : null),
            new("meeting-pause", "Pause or resume the recording", "Meeting", "/v1/meeting/toggle-pause", true, state => state.Recording && state.Paused ? "Resume" : null),
            new("meeting-mute", "Mute or unmute my microphone in the recording", "Meeting", "/v1/meeting/toggle-mute", true, state => state.Recording && state.Muted ? "Unmute" : null),
            new("annotate", "Start or stop an annotation", "Notes", "/v1/app/annotate", true, _ => null),
            new("new-note", "New note", "Notes", "/v1/app/new-note", true, _ => null),
            new("show", "Show Librelog", "Notes", "/v1/app/show", true, _ => null),
        ];

        public LibrelogCommands()
        {
            foreach (var key in Keys)
            {
                this.AddParameter(key.Id, key.Name, key.Group);
            }
        }

        private LibrelogPlugin Librelog => (LibrelogPlugin)this.Plugin;

        protected override Boolean OnLoad()
        {
            this.Librelog.StateChanged += this.ShowState;
            return true;
        }

        protected override Boolean OnUnload()
        {
            this.Librelog.StateChanged -= this.ShowState;
            return true;
        }

        protected override void RunCommand(String actionParameter)
        {
            if (Find(actionParameter) is { } key)
            {
                _ = this.Librelog.RunAsync(key.Path, key.Named);
            }
        }

        protected override String? GetCommandDisplayName(String actionParameter, PluginImageSize imageSize) =>
            Find(actionParameter) is { } key ? key.Active(this.Librelog.State) ?? key.Name : null;

        private static Key? Find(String id) => Array.Find(Keys, key => key.Id == id);

        private void ShowState()
        {
            foreach (var key in Keys)
            {
                this.ActionImageChanged(key.Id);
            }
        }
    }
}
