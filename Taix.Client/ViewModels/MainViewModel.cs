using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Windows.Input;
using Avalonia.Threading;
using Taix.Client.Foundation;
using Taix.Client.Foundation.Rx;
using Taix.Client.Controls.Base;
using Taix.Client.Controls.Navigation.Models;
using Taix.Client.Controls.Window;
using Taix.Client.Models;
using Taix.Client.Servicers.Interfaces;
using Taix.Client.Servicers.Updater;
using Taix.Client.Shared.Servicers.Interfaces;
using Taix.Client.Views;
using Taix.Client.Logging;

namespace Taix.Client.ViewModels;

public class MainViewModel : MainWindowModel, IToastService, INavigationService, INavigationDataService
{
    private readonly IAppConfig _appConfig;
    private readonly IServiceProvider _serviceProvider;
    private readonly IBackendHealthProbe _backendHealthProbe;
    private readonly IBackendConnectionService _backendConnectionService;
    private readonly IProcessService _processService;
    private readonly string[] _pages = [nameof(IndexPage), nameof(ChartPage), nameof(DataPage), nameof(CategoryPage)];
    private readonly CompositeDisposable _disposables = new();
    private bool _isNavigatingBack;
    private bool _disconnectedNotified;

    private ISearchService? _searchService;
    private SearchPaletteViewModel? _searchVm;
    private bool _isSearchOpen;

    public MainViewModel(
        IServiceProvider serviceProvider,
        IAppConfig appConfig,
        IBackendConnectionService backendConnectionService,
        IBackendHealthProbe backendHealthProbe,
        IProcessService processService
    )
    {
        _serviceProvider = serviceProvider;
        _appConfig = appConfig;
        _backendConnectionService = backendConnectionService;
        _backendHealthProbe = backendHealthProbe;
        _processService = processService;
        ServiceProvider = serviceProvider;

        _backendConnectionService.StatusChanged += OnBackendStatusChanged;
        ConnectionStatus = _backendConnectionService.Status;

        OnSelectedCommand = AsyncRelayCommand.Create<object>(OnSelectedCommandHandle);
        GotoPageCommand = AsyncRelayCommand.Create<object>(OnGotoPageCommand);
        OpenPluginUiCommand = AsyncRelayCommand.CreateFromTask(OnOpenPluginUiAsync);

#if !DEBUG
        Title = "Taix";
#else
        Title = "Taix -Debug";
#endif

        ObservablePropertyChangedExtensions.WhenPropertyChanged(this, x => x.Uri)
            .Where(uri => uri == nameof(IndexPage))
            .Subscribe(_ => Data = null)
            .DisposeWith(_disposables);

        InitNavigation();
    }

    private void OnBackendStatusChanged(object? sender, BackendConnectionChangedEventArgs e)
    {
        _ = Dispatcher.UIThread.InvokeAsync(() =>
        {
            if (ConnectionStatus != e.Current)
            {
                ConnectionStatus = e.Current;
            }

            if (e.Current == ConnectionStatus.Disconnected)
            {
                NotifyDisconnected();
            }
            else if (e.Current == ConnectionStatus.Connected)
            {
                _disconnectedNotified = false;
                if (e.Previous == ConnectionStatus.Disconnected)
                {
                    _ = RefreshConnectedStateAsync(true);
                }
            }
        });
    }

    private void NotifyDisconnected()
    {
        if (_disconnectedNotified) return;
        _disconnectedNotified = true;
        Error(ResourceStrings.ServerDisconnected);
    }

    private async Task HandleInitialConnectionAsync()
    {
        ConnectionStatus status;
        try
        {
            status = await _backendConnectionService.WaitForInitialCheckAsync();
        }
        catch (OperationCanceledException)
        {
            return;
        }

        await Dispatcher.UIThread.InvokeAsync(() =>
        {
            if (status == ConnectionStatus.Connected)
            {
                if (ConnectionStatus == ConnectionStatus.Disconnected) return;
                ConnectionStatus = ConnectionStatus.Connected;
                _disconnectedNotified = false;
                _ = RefreshConnectedStateAsync(false);
            }
            else if (status == ConnectionStatus.Disconnected)
            {
                if (ConnectionStatus == ConnectionStatus.Connected) return;
                ConnectionStatus = ConnectionStatus.Disconnected;
                NotifyDisconnected();
            }
        });
    }

    private async Task RefreshConnectedStateAsync(bool refreshCurrentPage)
    {
        try
        {
            await _appConfig.RefreshFromServerAsync();
        }
        catch (Exception ex)
        {
            Logger.Error($"同步配置失败: {ex.Message}", ex);
        }

        if (refreshCurrentPage)
        {
            RefreshCurrentPage();
        }
    }

    public ICommand OnSelectedCommand { get; }
    public ICommand GotoPageCommand { get; }

    /// <summary>
    /// 标题栏「插件」按钮：在默认浏览器里打开本地插件 Web UI
    /// </summary>
    public ICommand OpenPluginUiCommand { get; }

    private async Task OnOpenPluginUiAsync()
    {
        // 先探活：taix-shell 没起来时与其开一个打不开的标签页，不如直接告诉用户
        if (!await _backendHealthProbe.CheckAsync())
        {
            Error(ResourceStrings.ServerDisconnected);
            return;
        }

        try
        {
            _processService.OpenUrl(ServerEndpoints.PluginUiUrl);
        }
        catch (Exception ex)
        {
            Logger.Error($"打开插件界面失败: {ex.Message}", ex);
            Error(ResourceStrings.OpenPluginUiFailed);
        }
    }

    private void OnGotoPageCommand(object obj)
    {
        Uri = obj.ToString();
    }

    private void InitNavigation()
    {
        IndexUriList = new List<string>(_pages);

        Items =
        [
            new NavigationItemModel
            {
                UnSelectedIcon = IconTypes.Home,
                SelectedIcon = IconTypes.HomeSolid,
                Uri = nameof(IndexPage),
                ID = -1,
            },
            new NavigationItemModel
            {
                UnSelectedIcon = IconTypes.ZeroBars,
                SelectedIcon = IconTypes.ZeroBars,
                Uri = nameof(ChartPage),
                ID = 1,
            },
            new NavigationItemModel
            {
                UnSelectedIcon = IconTypes.BulletedList,
                SelectedIcon = IconTypes.BulletedList,
                Uri = nameof(DataPage),
                ID = 2,
            },
            new NavigationItemModel
            {
                UnSelectedIcon = IconTypes.Folder,
                SelectedIcon = IconTypes.FolderFill,
                Uri = nameof(CategoryPage),
                ID = 3,
            }
        ];
    }


    public void Toast(string content, ToastType type = ToastType.Info, IconTypes icon = IconTypes.Accept)
    {
        ToastContent = content;
        ToastIcon = icon;
        ToastType = type;
        IsShowToast = true;
    }

    public void Error(string message)
    {
        Toast(message, ToastType.Error, IconTypes.Error);
    }

    public void Info(string message)
    {
        Toast(message, ToastType.Info, IconTypes.Info);
    }

    public void Success(string message)
    {
        Toast(message, ToastType.Success);
    }

    public void NavigateTo(string pageName, object? data = null)
    {
        System.Diagnostics.Debug.WriteLine($"[MainViewModel] NavigateTo: {pageName}, setting IsNavigatingBack = false");
        _isNavigatingBack = false; // 新导航重置返回状态
        Data = data;
        Uri = pageName;
    }

    public void GoBack()
    {
        System.Diagnostics.Debug.WriteLine($"[MainViewModel] GoBack called, setting IsNavigatingBack = true");
        _isNavigatingBack = true; // 设置返回导航标记
        PageContainer?.Back();
    }

    /// <summary>
    /// 当前是否为返回导航
    /// </summary>
    public bool IsNavigatingBack => _isNavigatingBack;

    /// <summary>
    /// 重置导航状态
    /// </summary>
    public void ResetNavigationState()
    {
        _isNavigatingBack = false;
    }

    /// <summary>
    /// 刷新当前页面数据
    /// </summary>
    public void RefreshCurrentPage()
    {
        if (PageContainer?.CurrentViewModel != null)
            _ = PageContainer.CurrentViewModel.RefreshAsync();
    }

    private bool _isStartupInitCompleted;

    public void LoadDefaultPage()
    {
        LoadDefaultPageInternal();

        // 订阅全局搜索 Toggle 请求。延迟到这里订阅以规避 MainViewModel↔SearchService 的构造期循环依赖
        // （SearchService 注入 INavigationService=本实例）。此时单例均已构造完毕。
        if (_searchService == null)
        {
            _searchService = _serviceProvider.GetService(typeof(ISearchService)) as ISearchService;
            if (_searchService != null)
            {
                _searchService.SearchToggleRequested += OnSearchToggle;
            }
        }

        if (_isStartupInitCompleted) return;
        _isStartupInitCompleted = true;
        _ = HandleInitialConnectionAsync();

        var config = _appConfig.GetConfig();
        if (config.General.IsAutoUpdate)
        {
            var updateService = ServiceLocator.GetService<UpdateCheckerService>();
            if (updateService != null)
            {
                _ = Task.Run(async () =>
                {
                    await Task.Delay(TimeSpan.FromSeconds(5));
                    await updateService.AutoCheckForUpdatesAsync();
                });
            }
        }

    }

    private void LoadDefaultPageInternal()
    {
        var config = _appConfig.GetConfig();
        var startPageIndex = config.General.StartPage;
        if (startPageIndex >= 0 && startPageIndex < Items.Count)
        {
            NavSelectedItem = Items[startPageIndex];
            Uri = Items[startPageIndex].Uri;
        }
    }

    private void OnSelectedCommandHandle(object obj)
    {
        if (!string.IsNullOrEmpty(NavSelectedItem?.Uri))
            Uri = NavSelectedItem.Uri;
    }

    public void Dispose()
    {
        _backendConnectionService.StatusChanged -= OnBackendStatusChanged;

        if (_searchService != null)
        {
            _searchService.SearchToggleRequested -= OnSearchToggle;
            _searchService = null;
        }
        _searchVm?.Dispose();
        _searchVm = null;

        _disposables.Dispose();
    }

    public bool IsSearchOpen
    {
        get => _isSearchOpen;
        set
        {
            if (_isSearchOpen == value) return;
            _isSearchOpen = value;
            OnPropertyChanged();

            // 展开时确保搜索 VM 就绪，并把它的关闭回调接到本状态
            if (value)
            {
                EnsureSearchVm();
                // 每次展开重新加载，确保拿到分类增删改后的最新语料
                _ = _searchVm?.RefreshAsync();
            }
        }
    }

    public SearchPaletteViewModel SearchVm
    {
        get
        {
            EnsureSearchVm();
            return _searchVm!;
        }
    }

    private void EnsureSearchVm()
    {
        if (_searchVm != null) return;
        _searchVm = _serviceProvider.GetService(typeof(SearchPaletteViewModel)) as SearchPaletteViewModel;
        if (_searchVm != null)
        {
            // 导航跳转/清除后统一收口到 IsSearchOpen，无需独立窗口的关闭逻辑
            _searchVm.CloseRequested = () => IsSearchOpen = false;
        }
    }

    private void OnSearchToggle()
    {
        IsSearchOpen = !IsSearchOpen;
    }
}
