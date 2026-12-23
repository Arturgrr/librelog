namespace Loupedeck.LibrelogPlugin
{
    /// <summary>The keys work in every app, so the plugin follows none.</summary>
    public class LibrelogApplication : ClientApplication
    {
        protected override String GetProcessName() => "";

        protected override String GetBundleName() => "";

        public override ClientApplicationStatus GetApplicationStatus() => ClientApplicationStatus.Unknown;
    }
}
