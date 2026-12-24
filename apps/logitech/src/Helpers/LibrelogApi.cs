namespace Loupedeck.LibrelogPlugin
{
    using System.Net;
    using System.Net.Http.Headers;
    using System.Text;
    using System.Text.Json;

    /// <summary>What Librelog is doing, as far as the keys show it.</summary>
    public sealed record LibrelogState(Boolean Running, Boolean Dictating, Boolean Recording, Boolean Paused, Boolean Muted)
    {
        public static readonly LibrelogState Off = new(false, false, false, false, false);
    }

    /// <summary>An answer that says why Librelog did not do something, in words for the person.</summary>
    public sealed class LibrelogException(String message) : Exception(message);

    /// <summary>
    /// The running app's local API: found through the discovery file it writes beside its
    /// database, and reached only on this computer with the token in that file.
    /// </summary>
    public sealed class LibrelogApi : IDisposable
    {
        public const String NotRunning = "Open Librelog and turn on Settings > Agents and integrations > Local transcription API.";

        private readonly HttpClient _client = new(new HttpClientHandler { UseProxy = false, AllowAutoRedirect = false })
        {
            Timeout = TimeSpan.FromSeconds(10),
        };

        private readonly String _discovery;

        public LibrelogApi(String? discovery = null) => this._discovery = discovery ?? DefaultDiscovery();

        public static String DefaultDiscovery()
        {
            var database = Environment.GetEnvironmentVariable("LIBRELOG_DB_PATH");
            var folder = String.IsNullOrWhiteSpace(database) ? null : Path.GetDirectoryName(database);
            folder ??= OperatingSystem.IsMacOS()
                ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Library", "Application Support", "librelog")
                : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "librelog");
            return Path.Combine(folder, "transcription-api.json");
        }

        public async Task PostAsync(String path, Boolean named)
        {
            using var body = named ? new StringContent("{\"from\":\"Logitech\"}", Encoding.UTF8, "application/json") : null;
            using var _ = await this.SendAsync(HttpMethod.Post, path, body).ConfigureAwait(false);
        }

        public async Task<LibrelogState> StateAsync()
        {
            if (!File.Exists(this._discovery))
            {
                return LibrelogState.Off;
            }
            using var dictation = await this.SendAsync(HttpMethod.Get, "/v1/dictation/status", null).ConfigureAwait(false);
            using var meeting = await this.SendAsync(HttpMethod.Get, "/v1/meeting/status", null).ConfigureAwait(false);
            var recording = meeting.RootElement.GetProperty("meeting");
            return new LibrelogState(
                true,
                dictation.RootElement.GetProperty("dictation").GetProperty("phase").GetString() is "starting" or "recording",
                recording.GetProperty("phase").GetString() is "starting" or "recording",
                recording.GetProperty("paused").GetBoolean(),
                recording.GetProperty("muted").GetBoolean());
        }

        public void Dispose() => this._client.Dispose();

        private async Task<JsonDocument> SendAsync(HttpMethod method, String path, HttpContent? body)
        {
            var (address, token) = this.Discover();
            using var request = new HttpRequestMessage(method, new Uri(address, path)) { Content = body };
            request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token);
            try
            {
                using var response = await this._client.SendAsync(request).ConfigureAwait(false);
                var text = await response.Content.ReadAsStringAsync().ConfigureAwait(false);
                return response.IsSuccessStatusCode
                    ? JsonDocument.Parse(text)
                    : throw new LibrelogException(Reason(response.StatusCode, text));
            }
            catch (Exception error) when (error is HttpRequestException or TaskCanceledException)
            {
                // The file outlives a crash of the app.
                throw new LibrelogException(NotRunning);
            }
            catch (JsonException)
            {
                throw new LibrelogException("Librelog gave an answer this plugin does not understand. Update both.");
            }
        }

        private (Uri Address, String Token) Discover()
        {
            try
            {
                // Its token lets anyone holding it dictate and record.
                if (!OperatingSystem.IsWindows()
                    && (File.GetUnixFileMode(this._discovery) & (UnixFileMode.GroupRead | UnixFileMode.GroupWrite | UnixFileMode.OtherRead | UnixFileMode.OtherWrite)) != 0)
                {
                    throw new LibrelogException("Other users can read Librelog's token. Turn its local transcription API off and on.");
                }
                using var file = JsonDocument.Parse(File.ReadAllText(this._discovery));
                var root = file.RootElement;
                if (root.GetProperty("api_version").GetInt32() != 1)
                {
                    throw new LibrelogException("This Librelog needs a newer plugin.");
                }
                var address = new Uri(root.GetProperty("url").GetString()!);
                var token = root.GetProperty("token").GetString()!;
                return address.Scheme == "http" && address.Host == "127.0.0.1"
                    ? (address, token)
                    : throw new LibrelogException("Librelog's discovery file names another computer, so its token is not sent.");
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                throw new LibrelogException(NotRunning);
            }
            catch (Exception error) when (error is JsonException or KeyNotFoundException or InvalidOperationException or UriFormatException or ArgumentNullException)
            {
                throw new LibrelogException("Librelog's discovery file is damaged. Turn its local transcription API off and on.");
            }
        }

        private static String Reason(HttpStatusCode status, String text)
        {
            try
            {
                using var body = JsonDocument.Parse(text);
                return body.RootElement.GetProperty("error").GetProperty("message").GetString() ?? $"Librelog answered {(Int32)status}.";
            }
            catch (Exception error) when (error is JsonException or KeyNotFoundException or InvalidOperationException)
            {
                return $"Librelog answered {(Int32)status}.";
            }
        }
    }
}
