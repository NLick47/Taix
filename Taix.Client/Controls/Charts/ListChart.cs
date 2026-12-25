using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using System.Windows.Input;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Documents;
using Avalonia.Controls.Primitives;
using Avalonia.Interactivity;
using Avalonia.Threading;
using Avalonia.VisualTree;
using Taix.Client.Controls.Base;
using Taix.Client.Controls.Charts.Model;
using Taix.Client.Controls.Input;
using Taix.Client.Servicers;

namespace Taix.Client.Controls.Charts;

public enum ContextMenuType
{
    App,
    WebSite,
    AppDetail,
    WebSiteDetail
}

public class ListChart : TemplatedControl
{
    public static readonly DirectProperty<ListChart, IEnumerable<ChartsDataModel>> DataProperty =
        AvaloniaProperty.RegisterDirect<ListChart, IEnumerable<ChartsDataModel>>(
            nameof(Data), o => o.Data, (o, v) => o.Data = v);

    public static readonly DirectProperty<ListChart, bool> IsSearchProperty =
        AvaloniaProperty.RegisterDirect<ListChart, bool>(
            nameof(IsSearch), o => o.IsSearch, (o, v) => o.IsSearch = v);

    public static readonly DirectProperty<ListChart, bool> IsCanScrollProperty =
        AvaloniaProperty.RegisterDirect<ListChart, bool>(
            nameof(IsCanScroll), o => o.IsCanScroll, (o, v) => o.IsCanScroll = v);

    public static readonly DirectProperty<ListChart, ICommand> ClickCommandProperty =
        AvaloniaProperty.RegisterDirect<ListChart, ICommand>(
            nameof(ClickCommand), o => o.ClickCommand, (o, v) => o.ClickCommand = v);

    public static readonly DirectProperty<ListChart, ContextMenuType> MenuTypeProperty =
        AvaloniaProperty.RegisterDirect<ListChart, ContextMenuType>(
            nameof(MenuType), o => o.MenuType, (o, v) => o.MenuType = v);

    public static readonly DirectProperty<ListChart, bool> IsShowBadgeProperty =
        AvaloniaProperty.RegisterDirect<ListChart, bool>(
            nameof(IsShowBadge), o => o.IsShowBadge, (o, v) => o.IsShowBadge = v);

    public static readonly DirectProperty<ListChart, double> IconSizeProperty =
        AvaloniaProperty.RegisterDirect<ListChart, double>(
            nameof(IconSize), o => o.IconSize, (o, v) => o.IconSize = v);

    public static readonly DirectProperty<ListChart, double> DataMaxValueProperty =
        AvaloniaProperty.RegisterDirect<ListChart, double>(
            nameof(DataMaxValue), o => o.DataMaxValue, (o, v) => o.DataMaxValue = v);

    public static readonly DirectProperty<ListChart, bool> IsCompactSearchHeaderProperty =
        AvaloniaProperty.RegisterDirect<ListChart, bool>(
            nameof(IsCompactSearchHeader), o => o.IsCompactSearchHeader, (o, v) => o.IsCompactSearchHeader = v);

    public static readonly DirectProperty<ListChart, bool> IsScrollIsolationEnabledProperty =
        AvaloniaProperty.RegisterDirect<ListChart, bool>(
            nameof(IsScrollIsolationEnabled), o => o.IsScrollIsolationEnabled, (o, v) => o.IsScrollIsolationEnabled = v);

    private static readonly TimeSpan SearchDebounceDelay = TimeSpan.FromMilliseconds(150);

    private IEnumerable<ChartsDataModel> _data = [];
    private bool _isSearch;
    private bool _isCanScroll = true;
    private bool _isCompactSearchHeader;
    private bool _isScrollIsolationEnabled;
    private ICommand? _clickCommand;
    private ContextMenuType _menuType;
    private bool _isShowBadge;
    private double _iconSize = 25;
    private double _dataMaxValue;
    private string _searchText = string.Empty;

    private ListBox _listView;
    private TextBox _searchBox;
    private Run _countText;
    private EmptyData _emptyDataView;
    private ScrollViewer _scrollViewer;
    private DispatcherTimer _searchTimer;
    private bool _templateApplied;
    private bool _handlersAttached;
    private int _menuRequestSeq;

    public event EventHandler? OnItemClick;

    public IEnumerable<ChartsDataModel> Data
    {
        get => _data;
        set => SetAndRaise(DataProperty, ref _data, value);
    }

    public bool IsSearch
    {
        get => _isSearch;
        set => SetAndRaise(IsSearchProperty, ref _isSearch, value);
    }

    public bool IsCanScroll
    {
        get => _isCanScroll;
        set => SetAndRaise(IsCanScrollProperty, ref _isCanScroll, value);
    }

    public ICommand ClickCommand
    {
        get => _clickCommand;
        set => SetAndRaise(ClickCommandProperty, ref _clickCommand, value);
    }

    public ContextMenuType MenuType
    {
        get => _menuType;
        set => SetAndRaise(MenuTypeProperty, ref _menuType, value);
    }

    public bool IsShowBadge
    {
        get => _isShowBadge;
        set => SetAndRaise(IsShowBadgeProperty, ref _isShowBadge, value);
    }

    public double IconSize
    {
        get => _iconSize;
        set => SetAndRaise(IconSizeProperty, ref _iconSize, value);
    }

    public double DataMaxValue
    {
        get => _dataMaxValue;
        set => SetAndRaise(DataMaxValueProperty, ref _dataMaxValue, value);
    }

    public bool IsCompactSearchHeader
    {
        get => _isCompactSearchHeader;
        set => SetAndRaise(IsCompactSearchHeaderProperty, ref _isCompactSearchHeader, value);
    }

    public bool IsScrollIsolationEnabled
    {
        get => _isScrollIsolationEnabled;
        set => SetAndRaise(IsScrollIsolationEnabledProperty, ref _isScrollIsolationEnabled, value);
    }

    protected override Type StyleKeyOverride => typeof(ListChart);

    protected override void OnApplyTemplate(TemplateAppliedEventArgs e)
    {
        base.OnApplyTemplate(e);

        DetachHandlers();
        DetachScrollViewer();
        if (_listView != null)
            _listView.TemplateApplied -= OnListViewTemplateApplied;

        _listView = e.NameScope.Get<ListBox>("ListView");
        _listView.TemplateApplied += OnListViewTemplateApplied;
        _searchBox = e.NameScope.Get<TextBox>("SearchBox");
        _countText = e.NameScope.Get<Run>("CountText");
        _emptyDataView = e.NameScope.Find<EmptyData>("EmptyDataView");

        UpdateScrollability();
        RefreshDisplayData();

        _templateApplied = true;
    }

    protected override void OnPropertyChanged(AvaloniaPropertyChangedEventArgs change)
    {
        base.OnPropertyChanged(change);
        if (!_templateApplied) return;

        if (change.Property == DataProperty)
            RefreshDisplayData();
        else if (change.Property == IsCanScrollProperty)
            UpdateScrollability();
        else if (change.Property == IsScrollIsolationEnabledProperty)
            UpdateScrollChaining();
    }

    private void OnListViewTemplateApplied(object? sender, TemplateAppliedEventArgs e)
    {
        BindScrollViewer();
    }

    private void BindScrollViewer()
    {
        var scrollViewer = _listView?
            .GetVisualDescendants()
            .OfType<ScrollViewer>()
            .FirstOrDefault();

        if (ReferenceEquals(scrollViewer, _scrollViewer))
        {
            UpdateScrollChaining();
            return;
        }

        DetachScrollViewer();
        _scrollViewer = scrollViewer;
        if (_scrollViewer != null)
        {
            _scrollViewer.ScrollChanged += OnInnerScrollChanged;
            UpdateScrollChaining();
        }
    }

    private void DetachScrollViewer()
    {
        if (_scrollViewer == null) return;
        _scrollViewer.ScrollChanged -= OnInnerScrollChanged;
        _scrollViewer = null;
    }

    private void OnInnerScrollChanged(object? sender, ScrollChangedEventArgs e)
    {
        UpdateScrollChaining();
    }

    private void UpdateScrollChaining()
    {
        if (_scrollViewer == null) return;
        var hasOverflow = _scrollViewer.Extent.Height > _scrollViewer.Viewport.Height + 0.5;
        _scrollViewer.IsScrollChainingEnabled = !(IsScrollIsolationEnabled && hasOverflow);
    }

    protected override void OnLoaded(RoutedEventArgs e)
    {
        base.OnLoaded(e);
        AttachHandlers();
        BindScrollViewer();
    }

    protected override void OnUnloaded(RoutedEventArgs e)
    {
        base.OnUnloaded(e);

        StopSearchTimer();
        DetachHandlers();
    }

    private void AttachHandlers()
    {
        if (_handlersAttached) return;
        if (_listView == null && _searchBox == null) return;

        if (_listView != null)
        {
            _listView.AddHandler(ChartsItemTypeList.ContextMenuRequestedEvent, OnItemContextMenuRequested, RoutingStrategies.Bubble, true);
            _listView.AddHandler(ChartsItemTypeList.ItemClickRequestedEvent, OnItemClickRequested, RoutingStrategies.Bubble, true);
        }

        if (_searchBox != null)
            _searchBox.TextChanged += OnSearchTextChanged;

        _handlersAttached = true;
    }

    private void DetachHandlers()
    {
        if (!_handlersAttached) return;

        if (_listView != null)
        {
            _listView.RemoveHandler(ChartsItemTypeList.ContextMenuRequestedEvent, OnItemContextMenuRequested);
            _listView.RemoveHandler(ChartsItemTypeList.ItemClickRequestedEvent, OnItemClickRequested);
        }

        if (_searchBox != null)
            _searchBox.TextChanged -= OnSearchTextChanged;

        _handlersAttached = false;
    }


    private void RefreshDisplayData()
    {
        if (_listView == null) return;

        var source = Data as IReadOnlyList<ChartsDataModel> ?? Data?.ToList();
        if (source == null || source.Count == 0)
        {
            DataMaxValue = 0;
            if (_countText != null) _countText.Text = "0";
            _listView.ItemsSource = Array.Empty<ChartsDataModel>();
            if (_emptyDataView != null) _emptyDataView.IsVisible = true;
            return;
        }
        if (_emptyDataView != null) _emptyDataView.IsVisible = false;

        double maxValue = 0;
        for (var i = 0; i < source.Count; i++)
        {
            var v = source[i].Value;
            if (v > maxValue) maxValue = v;
        }

        if (maxValue < 10) maxValue = 10;
        DataMaxValue = Math.Round(maxValue / 2, MidpointRounding.AwayFromZero) * 2 + 2;

        UpdateDisplayList();
    }

    private void UpdateDisplayList()
    {
        if (_listView == null) return;

        var source = Data as IReadOnlyList<ChartsDataModel> ?? Data?.ToList();
        if (source == null || source.Count == 0)
        {
            _listView.ItemsSource = Array.Empty<ChartsDataModel>();
            if (_countText != null) _countText.Text = "0";
            return;
        }

        IReadOnlyList<ChartsDataModel> matches = source;
        var keyword = _searchText;
        if (!string.IsNullOrEmpty(keyword))
        {
            var result = new List<ChartsDataModel>(Math.Min(source.Count, 16));
            for (var i = 0; i < source.Count; i++)
            {
                var item = source[i];
                if (MatchesSearch(item, keyword))
                    result.Add(item);
            }
            matches = result;
        }

        if (_countText != null) _countText.Text = matches.Count.ToString();
        _listView.ItemsSource = matches.Count == 0 ? Array.Empty<ChartsDataModel>() : matches;
    }

    private void UpdateScrollability()
    {
        if (_listView == null) return;

        if (!IsCanScroll)
            _listView.Classes.Add("noScroll");
        else
            _listView.Classes.Remove("noScroll");
    }

    #region Search

    private void OnSearchTextChanged(object? sender, TextChangedEventArgs e)
    {
        var text = (_searchBox as InputBox)?.Text ?? string.Empty;
        if (text == _searchText) return;
        _searchText = text;
        StartSearchTimer();
    }

    private void StartSearchTimer()
    {
        if (_searchTimer == null)
        {
            _searchTimer = new DispatcherTimer { Interval = SearchDebounceDelay };
            _searchTimer.Tick += OnSearchTimerTick;
        }

        _searchTimer.Stop();
        _searchTimer.Start();
    }

    private void StopSearchTimer()
    {
        _searchTimer?.Stop();
    }

    private void OnSearchTimerTick(object? sender, EventArgs e)
    {
        StopSearchTimer();
        UpdateDisplayList();
    }

    private static bool MatchesSearch(ChartsDataModel item, string keyword)
    {
        if (string.IsNullOrEmpty(keyword)) return true;

        if ((item.Name?.Contains(keyword, StringComparison.OrdinalIgnoreCase) ?? false) ||
            (item.PopupText?.Contains(keyword, StringComparison.OrdinalIgnoreCase) ?? false))
            return true;

        var badges = item.BadgeList;
        if (badges == null) return false;

        // 针对 "忽略"/"ignore" 特殊处理：预先转小写一次，避免多次分配
        var lowerKeyword = keyword.ToLowerInvariant();
        if (ChartBadgeModel.IgnreLanguages.Contains(lowerKeyword))
        {
            for (var i = 0; i < badges.Count; i++)
                if (badges[i].Type == ChartBadgeType.Ignore) return true;
        }

        for (var i = 0; i < badges.Count; i++)
            if (badges[i].Name?.Contains(keyword, StringComparison.OrdinalIgnoreCase) ?? false)
                return true;

        return false;
    }

#endregion

    #region Events

    private void OnItemClickRequested(object? sender, RoutedEventArgs e)
    {
        if (e.Source is ChartsItemTypeList { Data: { } data })
        {
            OnItemClick?.Invoke(data, EventArgs.Empty);
            ClickCommand?.Execute(data);
        }
    }

    private async void OnItemContextMenuRequested(object? sender, RoutedEventArgs e)
    {
        if (e.Source is ChartsItemTypeList { Data: { } data })
        {
            var seq = ++_menuRequestSeq;
            var menu = await CreateMenuForDataAsync(data);
            if (menu == null || seq != _menuRequestSeq) return;

            CloseExistingMenu();
            _listView.ContextMenu = menu;
            menu.Closed += OnContextMenuClosed;
            menu.Open(_listView);
        }
    }

    private void CloseExistingMenu()
    {
        if (_listView.ContextMenu is { } existing)
        {
            existing.Closed -= OnContextMenuClosed;
            if (existing.IsOpen) existing.Close();
            _listView.ContextMenu = null;
        }
    }

    private void OnContextMenuClosed(object? sender, RoutedEventArgs e)
    {
        if (sender is ContextMenu menu)
        {
            menu.Closed -= OnContextMenuClosed;
            if (ReferenceEquals(_listView.ContextMenu, menu))
                _listView.ContextMenu = null;
        }
    }

    private async Task<ContextMenu?> CreateMenuForDataAsync(ChartsDataModel data)
    {
        var servicer = ServiceLocator.GetService<IContextMenuServicer>();
        return servicer == null ? null : await servicer.CreateContextMenuAsync(MenuType, data);
    }

    #endregion
}
