using System.Threading;
using System.Threading.Tasks;

namespace Taix.Client.Servicers.Interfaces;

public interface ILocalBackendStartupService
{
    Task<bool> EnsureReadyAsync(CancellationToken cancellationToken = default);
}
