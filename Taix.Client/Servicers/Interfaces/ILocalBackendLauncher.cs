namespace Taix.Client.Servicers.Interfaces;

public interface ILocalBackendLauncher
{
    bool IsRunning();

    bool TryLaunch();
}
