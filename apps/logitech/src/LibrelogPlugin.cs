namespace Loupedeck.LibrelogPlugin
{
    /// <summary>Drives the Librelog app on this computer from Logitech keys.</summary>
    public class LibrelogPlugin : Plugin
    {
        private static readonly TimeSpan PollEvery = TimeSpan.FromSeconds(1);

        private readonly LibrelogApi _api = new();
        private readonly CancellationTokenSource _unloaded = new();

        public override Boolean UsesApplicationApiOnly => true;

        public override Boolean HasNoApplication => true;

        public LibrelogState State { get; private set; } = LibrelogState.Off;

        /// <summary>Raised when the keys have something new to show.</summary>
        public event Action? StateChanged;

        public override void Load() => _ = this.FollowAsync();

        public override void Unload()
        {
            this._unloaded.Cancel();
            this._api.Dispose();
        }

        public async Task RunAsync(String path, Boolean named)
        {
            try
            {
                await this._api.PostAsync(path, named).ConfigureAwait(false);
                this.OnPluginStatusChanged(Loupedeck.PluginStatus.Normal, null);
            }
            catch (LibrelogException error)
            {
                this.OnPluginStatusChanged(Loupedeck.PluginStatus.Warning, error.Message);
            }
            catch (Exception error)
            {
                this.Log.Error(error, $"Could not run {path}");
            }
            await this.RefreshAsync().ConfigureAwait(false);
        }

        private async Task FollowAsync()
        {
            using var timer = new PeriodicTimer(PollEvery);
            try
            {
                do
                {
                    await this.RefreshAsync().ConfigureAwait(false);
                }
                while (await timer.WaitForNextTickAsync(this._unloaded.Token).ConfigureAwait(false));
            }
            catch (OperationCanceledException)
            {
                // The plugin was unloaded.
            }
        }

        private async Task RefreshAsync()
        {
            LibrelogState state;
            try
            {
                state = await this._api.StateAsync().ConfigureAwait(false);
            }
            catch (Exception)
            {
                state = LibrelogState.Off;
            }
            if (state != this.State)
            {
                this.State = state;
                this.StateChanged?.Invoke();
            }
        }
    }
}
