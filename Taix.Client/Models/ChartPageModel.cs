using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using Avalonia.Controls;
using Taix.Client.Controls.Charts.Model;
using Taix.Client.Controls.Select;
using Taix.Client.PageState;
using Taix.Client.Platform;
using Taix.Client.Shared.Models;

namespace Taix.Client.Models;

[GeneratePageState]
public partial class ChartPageModel : ModelBase
{
    private double _rowWidth;

    public bool HasAnyColumnSelection => _columnSelectedIndices.Count > 0 || _webColSelectedIndices.Count > 0;

    /// <summary>
    /// 图表行的实际宽度，由视图行为（RowWidthBehavior）回写
    /// </summary>
    public double RowWidth
    {
        get => _rowWidth;
        set
        {
            _rowWidth = value;
            OnPropertyChanged();
            OnPropertyChanged(nameof(ColumnChartWidth));
            OnPropertyChanged(nameof(CardsWidth));
        }
    }

    /// <summary>
    /// 雷达图宽度（macOS 内容区宽 32px，两块侧栏各分 16）
    /// </summary>
    public double RadarChartWidth => OperatingSystem.IsMacOS() ? 366 : 350;

    /// <summary>
    /// 「最为频繁」列表宽度
    /// </summary>
    public double TopListWidth => OperatingSystem.IsMacOS() ? 336 : 320;

    /// <summary>
    /// 行内柱状图宽度：空间足够（合并后 ≥560）时与雷达、最为频繁拼一行，
    /// 否则独占一行铺满
    /// </summary>
    public double ColumnChartWidth
    {
        get
        {
            if (_rowWidth <= 0) return double.NaN;
            var rest = RadarChartWidth + TopListWidth + 40; // 两块宽度 + 各自左margin + WrapPanel 外扩
            var merged = _rowWidth - rest;
            return merged >= 560 ? merged : _rowWidth - 20;
        }
    }

    /// <summary>
    /// 统计卡片行宽度：仅 macOS 下跟随内容区，其它平台维持固定 680
    /// </summary>
    public double CardsWidth
    {
        get
        {
            if (!PlatformHelper.IsMacOS) return 680;
            if (_rowWidth <= 0) return double.NaN;
            return _rowWidth - 20;
        }
    }

    private string _appCount;

    private List<int> _columnSelectedIndices = [];
    private List<ChartsDataModel> _data;

    private double _dataMaximum;
    private DateTime _date;
    private List<ChartsDataModel> _dayHoursData;
    private string _dayHoursSelectedTime;
    private string _diffAppCountType;
    private string _diffAppCountValue;

    private string _diffTotalTimeType;
    private string _diffTotalTimeValue;
    private bool _isCanColumnSelect = true;
    private double _lastWebPageCount;
    private double _lastWebSiteCount;

    private double _lastWebTotalTime;

    private DateTime _monthDate;

    private int _nameIndexStart;

    private List<ChartsDataModel> _radarData;

    private DateTime _weekDate;

    private ObservableCollection<string> _tabbarData;

    private int _tabbarSelectedIndex;

    private AppModel _top1App;

    private List<ChartsDataModel> _topData;

    private string _topHours;

    private string _totalHours;

    private List<ChartsDataModel> _webBrowseStatisticsData;

    private List<ChartsDataModel> _webCategoriesPieData;

    private List<int> _webColSelectedIndices = [];
    private double _webPageCount;
    private double _webSiteCount;

    private List<ChartsDataModel> _webSitesColSelectedData;

    private string _webSitesColSelectedTimeText;

    private List<ChartsDataModel> _webSitesTopData;
    private double _webTotalTime;

    private string _webTotalTimeText;
    private string _weekDateStr;



    private DateTime _yearDate;

    public List<SelectItemModel> PeriodOptions { get; set; } = [];

    [PageState(LookupFrom = nameof(ShowTypeOptions))]
    public new SelectItemModel ShowType
    {
        get => base.ShowType;
        set => base.ShowType = value;
    }


    [PageState(DataCache = true)]
    public List<ChartsDataModel> Data
    {
        get => _data;
        set
        {
            _data = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// tabbar data
    /// </summary>
    public ObservableCollection<string> TabbarData
    {
        get => _tabbarData;
        set
        {
            _tabbarData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// tabbar selected item index
    /// </summary>
    [PageState]
    public int TabbarSelectedIndex
    {
        get => _tabbarSelectedIndex;
        set
        {
            if (_tabbarSelectedIndex == value) return;
            _tabbarSelectedIndex = value;
            OnPropertyChanged();
        }
    }

    private SelectItemModel? _selectedPeriod;
    [PageState(LookupFrom = nameof(PeriodOptions))]
    public SelectItemModel? SelectedPeriod
    {
        get => _selectedPeriod;
        set { _selectedPeriod = value; OnPropertyChanged(); }
    }

    [PageState]
    public string WeekDateStr
    {
        get => _weekDateStr;
        set
        {
            _weekDateStr = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public DateTime Date
    {
        get => _date;
        set
        {
            _date = value;
            OnPropertyChanged();
        }
    }



    [PageState]
    public DateTime WeekDate
    {
        get => _weekDate;
        set
        {
            _weekDate = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public DateTime MonthDate
    {
        get => _monthDate;
        set
        {
            _monthDate = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public DateTime YearDate
    {
        get => _yearDate;
        set
        {
            _yearDate = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public int NameIndexStart
    {
        get => _nameIndexStart;
        set
        {
            _nameIndexStart = value;
            OnPropertyChanged();
        }
    }

    [PageState(DataCache = true)]
    public List<ChartsDataModel> TopData
    {
        get => _topData;
        set
        {
            _topData = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public double DataMaximum
    {
        get => _dataMaximum;
        set
        {
            _dataMaximum = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public string TotalHours
    {
        get => _totalHours;
        set
        {
            _totalHours = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public string TopHours
    {
        get => _topHours;
        set
        {
            _topHours = value;
            OnPropertyChanged();
        }
    }

    [PageState]
    public string AppCount
    {
        get => _appCount;
        set
        {
            _appCount = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 柱状图选中列索引
    /// </summary>
    [PageState]
    public List<int> ColumnSelectedIndices
    {
        get => _columnSelectedIndices;
        set
        {
            var next = value ?? [];
            if (_columnSelectedIndices.SequenceEqual(next)) return;
            _columnSelectedIndices = next;
            OnPropertyChanged();
            OnPropertyChanged(nameof(HasAnyColumnSelection));
        }
    }

    /// <summary>
    /// 指定时段app数据
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> DayHoursData
    {
        get => _dayHoursData;
        set
        {
            _dayHoursData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 选中时段
    /// </summary>
    [PageState]
    public string DayHoursSelectedTime
    {
        get => _dayHoursSelectedTime;
        set
        {
            _dayHoursSelectedTime = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 是否允许选择
    /// </summary>
    [PageState]
    public bool IsCanColumnSelect
    {
        get => _isCanColumnSelect;
        set
        {
            _isCanColumnSelect = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 雷达图数据
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> RadarData
    {
        get => _radarData;
        set
        {
            _radarData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 使用时间最长的应用
    /// </summary>
    [PageState]
    public AppModel Top1App
    {
        get => _top1App;
        set
        {
            _top1App = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 时长对比上一周期变化（0无变化，1增加，-1减少）
    /// </summary>
    [PageState]
    public string DiffTotalTimeType
    {
        get => _diffTotalTimeType;
        set
        {
            _diffTotalTimeType = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 应用量对比上一周期变化（0无变化，1增加，-1减少）
    /// </summary>
    [PageState]
    public string DiffAppCountType
    {
        get => _diffAppCountType;
        set
        {
            _diffAppCountType = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 时长差异值
    /// </summary>
    [PageState]
    public string DiffTotalTimeValue
    {
        get => _diffTotalTimeValue;
        set
        {
            _diffTotalTimeValue = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 应用量差异值
    /// </summary>
    [PageState]
    public string DiffAppCountValue
    {
        get => _diffAppCountValue;
        set
        {
            _diffAppCountValue = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页分类统计饼图数据
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> WebCategoriesPieData
    {
        get => _webCategoriesPieData;
        set
        {
            _webCategoriesPieData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览时长统计数据（柱状图）
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> WebBrowseStatisticsData
    {
        get => _webBrowseStatisticsData;
        set
        {
            _webBrowseStatisticsData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览总时长
    /// </summary>
    [PageState]
    public string WebTotalTimeText
    {
        get => _webTotalTimeText;
        set
        {
            _webTotalTimeText = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览总时长
    /// </summary>
    [PageState]
    public double WebTotalTime
    {
        get => _webTotalTime;
        set
        {
            _webTotalTime = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 站点浏览数量
    /// </summary>
    [PageState]
    public double WebSiteCount
    {
        get => _webSiteCount;
        set
        {
            _webSiteCount = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览数量
    /// </summary>
    [PageState]
    public double WebPageCount
    {
        get => _webPageCount;
        set
        {
            _webPageCount = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 上一个周期网页浏览总时长
    /// </summary>
    [PageState]
    public double LastWebTotalTime
    {
        get => _lastWebTotalTime;
        set
        {
            _lastWebTotalTime = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 上一个周期站点浏览数量
    /// </summary>
    [PageState]
    public double LastWebSiteCount
    {
        get => _lastWebSiteCount;
        set
        {
            _lastWebSiteCount = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 上一个周期网页浏览数量
    /// </summary>
    [PageState]
    public double LastWebPageCount
    {
        get => _lastWebPageCount;
        set
        {
            _lastWebPageCount = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页站点最为频繁
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> WebSitesTopData
    {
        get => _webSitesTopData;
        set
        {
            _webSitesTopData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览数据柱状图选中列索引
    /// </summary>
    [PageState]
    public List<int> WebColSelectedIndices
    {
        get => _webColSelectedIndices;
        set
        {
            var next = value ?? [];
            if (_webColSelectedIndices.SequenceEqual(next)) return;
            _webColSelectedIndices = next;
            OnPropertyChanged();
            OnPropertyChanged(nameof(HasAnyColumnSelection));
        }
    }

    /// <summary>
    /// 网页浏览数据柱状图选中列数据
    /// </summary>
    [PageState(DataCache = true)]
    public List<ChartsDataModel> WebSitesColSelectedData
    {
        get => _webSitesColSelectedData;
        set
        {
            _webSitesColSelectedData = value;
            OnPropertyChanged();
        }
    }

    /// <summary>
    /// 网页浏览数据柱状图选择列时间
    /// </summary>
    [PageState]
    public string WebSitesColSelectedTimeText
    {
        get => _webSitesColSelectedTimeText;
        set
        {
            _webSitesColSelectedTimeText = value;
            OnPropertyChanged();
        }
    }
}

    