using System.Threading;
using System.Threading.Tasks;

namespace Taix.Client.Servicers.Interfaces;

/// <summary>客户端启动时按需拉起本地 taix-shell，仅对本次会话生效。</summary>
public interface ILocalBackendLauncher
{
    /// <summary>确保本地后台可用；返回是否通过健康检查。</summary>
    Task<bool> EnsureStartedAsync(CancellationToken cancellationToken = default);
}
