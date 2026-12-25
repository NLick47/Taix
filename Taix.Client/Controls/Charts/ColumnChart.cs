using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Media;
using Taix.Client.Controls.Base;
using Taix.Client.Controls.Charts.Model;
using Taix.Client.Shared.Librarys;

namespace Taix.Client.Controls.Charts;

public class ColumnChart : TemplatedControl
{
    public static readonly DirectProperty<ColumnChart, IEnumerable<ChartsDataModel>> DataProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, IEnumerable<ChartsDataModel>>(
            nameof(Data), o => o.Data, (o, v) => o.Data = v);

    public static readonly DirectProperty<ColumnChart, double> DataMaximumProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, double>(
            nameof(DataMaximum), o => o.DataMaximum, (o, v) => o.DataMaximum = v);

    public static readonly DirectProperty<ColumnChart, int> NameIndexStartProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, int>(
            nameof(NameIndexStart), o => o.NameIndexStart, (o, v) => o.NameIndexStart = v);

    public static readonly DirectProperty<ColumnChart, bool> IsStackProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsStack), o => o.IsStack, (o, v) => o.IsStack = v);

    public static readonly DirectProperty<ColumnChart, bool> IsShowTotalProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsShowTotal), o => o.IsShowTotal, (o, v) => o.IsShowTotal = v);

    public static readonly DirectProperty<ColumnChart, bool> IsCanColumnSelectProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsCanColumnSelect), o => o.IsCanColumnSelect, (o, v) => o.IsCanColumnSelect = v);

    public static readonly DirectProperty<ColumnChart, int> ColumnSelectedIndexProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, int>(
            nameof(ColumnSelectedIndex), o => o.ColumnSelectedIndex, (o, v) => o.ColumnSelectedIndex = v);

    public static readonly DirectProperty<ColumnChart, bool> IsMultiSelectProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsMultiSelect), o => o.IsMultiSelect, (o, v) => o.IsMultiSelect = v);

    public static readonly DirectProperty<ColumnChart, List<int>> ColumnSelectedIndicesProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, List<int>>(
            nameof(ColumnSelectedIndices), o => o.ColumnSelectedIndices, (o, v) => o.ColumnSelectedIndices = v);

    public static readonly DirectProperty<ColumnChart, bool> IsShowCategoryProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsShowCategory), o => o.IsShowCategory, (o, v) => o.IsShowCategory = v);

    public static readonly DirectProperty<ColumnChart, ChartDataValueType> DataValueTypeProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, ChartDataValueType>(
            nameof(DataValueType), o => o.DataValueType, (o, v) => o.DataValueType = v);

    public static readonly DirectProperty<ColumnChart, string> TotalProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, string>(
            nameof(Total), o => o.Total, (o, v) => o.Total = v);

    public static readonly DirectProperty<ColumnChart, string> UnitProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, string>(
            nameof(Unit), o => o.Unit, (o, v) => o.Unit = v);

    public static readonly DirectProperty<ColumnChart, string> MaximumProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, string>(
            nameof(Maximum), o => o.Maximum, (o, v) => o.Maximum = v);

    public static readonly DirectProperty<ColumnChart, string> MedianProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, string>(
            nameof(Median), o => o.Median, (o, v) => o.Median = v);

    public static readonly DirectProperty<ColumnChart, List<ChartColumnInfoModel>> ColumnInfoListProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, List<ChartColumnInfoModel>>(
            nameof(ColumnInfoList), o => o.ColumnInfoList, (o, v) => o.ColumnInfoList = v);

    public static readonly DirectProperty<ColumnChart, List<ChartColumnInfoModel>> ColumnValuesInfoListProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, List<ChartColumnInfoModel>>(
            nameof(ColumnValuesInfoList), o => o.ColumnValuesInfoList, (o, v) => o.ColumnValuesInfoList = v);

    public static readonly DirectProperty<ColumnChart, bool> IsShowValuesPopupProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, bool>(
            nameof(IsShowValuesPopup), o => o.IsShowValuesPopup, (o, v) => o.IsShowValuesPopup = v);

    public static readonly DirectProperty<ColumnChart, Control> ValuesPopupPlacementTargetProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, Control>(
            nameof(ValuesPopupPlacementTarget), o => o.ValuesPopupPlacementTarget, (o, v) => o.ValuesPopupPlacementTarget = v);

    public static readonly DirectProperty<ColumnChart, double> ValuesPopupHorizontalOffsetProperty =
        AvaloniaProperty.RegisterDirect<ColumnChart, double>(
            nameof(ValuesPopupHorizontalOffset), o => o.ValuesPopupHorizontalOffset, (o, v) => o.ValuesPopupHorizontalOffset = v);

    private IEnumerable<ChartsDataModel> _data = [];
    private double _dataMaximum;
    private int _nameIndexStart;
    private bool _isStack;
    private bool _isShowTotal = true;
    private bool _isCanColumnSelect;
    private int _columnSelectedIndex = -1;
    private bool _isMultiSelect;
    private List<int> _columnSelectedIndices = [];
    private bool _isShowCategory = true;
    private ChartDataValueType _dataValueType;
    private string _total = string.Empty;
    private string _unit = string.Empty;
    private string _maximum = string.Empty;
    private string _median = string.Empty;
    private List<ChartColumnInfoModel> _columnInfoList;
    private List<ChartColumnInfoModel> _columnValuesInfoList;
    private bool _isShowValuesPopup;
    private Control _valuesPopupPlacementTarget;
    private double _valuesPopupHorizontalOffset;

    private ColumnChartCanvas? _chartCanvas;
    private EmptyData? _emptyDataView;
    private Border? _chartBorder;

    public IEnumerable<ChartsDataModel> Data { get => _data; set => SetAndRaise(DataProperty, ref _data, value); }
    public double DataMaximum { get => _dataMaximum; set => SetAndRaise(DataMaximumProperty, ref _dataMaximum, value); }
    public int NameIndexStart { get => _nameIndexStart; set => SetAndRaise(NameIndexStartProperty, ref _nameIndexStart, value); }
    public bool IsStack { get => _isStack; set => SetAndRaise(IsStackProperty, ref _isStack, value); }
    public bool IsShowTotal { get => _isShowTotal; set => SetAndRaise(IsShowTotalProperty, ref _isShowTotal, value); }
    public bool IsCanColumnSelect { get => _isCanColumnSelect; set => SetAndRaise(IsCanColumnSelectProperty, ref _isCanColumnSelect, value); }
    public int ColumnSelectedIndex { get => _columnSelectedIndex; set => SetAndRaise(ColumnSelectedIndexProperty, ref _columnSelectedIndex, value); }
    public bool IsMultiSelect { get => _isMultiSelect; set => SetAndRaise(IsMultiSelectProperty, ref _isMultiSelect, value); }
    public List<int> ColumnSelectedIndices { get => _columnSelectedIndices; set => SetAndRaise(ColumnSelectedIndicesProperty, ref _columnSelectedIndices, value ?? []); }
    public bool IsShowCategory { get => _isShowCategory; set => SetAndRaise(IsShowCategoryProperty, ref _isShowCategory, value); }
    public ChartDataValueType DataValueType { get => _dataValueType; set => SetAndRaise(DataValueTypeProperty, ref _dataValueType, value); }
    public string Total { get => _total; set => SetAndRaise(TotalProperty, ref _total, value); }
    public string Unit { get => _unit; set => SetAndRaise(UnitProperty, ref _unit, value); }
    public string Maximum { get => _maximum; set => SetAndRaise(MaximumProperty, ref _maximum, value); }
    public string Median { get => _median; set => SetAndRaise(MedianProperty, ref _median, value); }
    public List<ChartColumnInfoModel> ColumnInfoList { get => _columnInfoList; set => SetAndRaise(ColumnInfoListProperty, ref _columnInfoList, value); }
    public List<ChartColumnInfoModel> ColumnValuesInfoList { get => _columnValuesInfoList; set => SetAndRaise(ColumnValuesInfoListProperty, ref _columnValuesInfoList, value); }
    public bool IsShowValuesPopup { get => _isShowValuesPopup; set => SetAndRaise(IsShowValuesPopupProperty, ref _isShowValuesPopup, value); }
    public Control ValuesPopupPlacementTarget { get => _valuesPopupPlacementTarget; set => SetAndRaise(ValuesPopupPlacementTargetProperty, ref _valuesPopupPlacementTarget, value); }
    public double ValuesPopupHorizontalOffset { get => _valuesPopupHorizontalOffset; set => SetAndRaise(ValuesPopupHorizontalOffsetProperty, ref _valuesPopupHorizontalOffset, value); }

    protected override Type StyleKeyOverride => typeof(ColumnChart);

    protected override void OnApplyTemplate(TemplateAppliedEventArgs e)
    {
        base.OnApplyTemplate(e);
        _chartCanvas = e.NameScope.Find<ColumnChartCanvas>("TypeColumnCanvas");
        if (_chartCanvas != null)
        {
            _chartCanvas.SetOwner(this);
            _chartCanvas.Cursor = new Cursor(IsCanColumnSelect ? StandardCursorType.Hand : StandardCursorType.Arrow);
        }
        _emptyDataView = e.NameScope.Find<EmptyData>("EmptyDataView");
        _chartBorder = e.NameScope.Find<Border>("ChartBorder");
        UpdateVisibility();
        UpdateComputedValues();
        _chartCanvas?.SyncSelectionLegend();
        _chartCanvas?.InvalidateVisual();
    }

    protected override void OnPropertyChanged(AvaloniaPropertyChangedEventArgs change)
    {
        base.OnPropertyChanged(change);
        if (change.Property == DataProperty || change.Property == DataMaximumProperty ||
            change.Property == IsStackProperty || change.Property == NameIndexStartProperty)
        {
            UpdateVisibility();
            UpdateComputedValues();
            _chartCanvas?.ResetInteractionState();
            _chartCanvas?.SyncSelectionLegend();
            _chartCanvas?.InvalidateVisual();
        }

        if (change.Property == ColumnSelectedIndexProperty || change.Property == ColumnSelectedIndicesProperty ||
            change.Property == IsMultiSelectProperty)
        {
            _chartCanvas?.InvalidateVisual();
            _chartCanvas?.SyncSelectionLegend();
        }

        if (change.Property == IsCanColumnSelectProperty && _chartCanvas != null)
        {
            _chartCanvas.Cursor = new Cursor(IsCanColumnSelect ? StandardCursorType.Hand : StandardCursorType.Arrow);
        }
    }

    internal void UpdateComputedValues()
    {
        var list = Data?.ToList();
        if (list == null || list.Count == 0 || list[0]?.Values == null || list[0].Values.Length == 0)
        {
            Maximum = Median = Total = string.Empty;
            ColumnInfoList = null;
            return;
        }

        var colValueCount = list[0].Values.Length;
        var tempValueArr = new double[colValueCount];
        double maxValue = 0;

        foreach (var item in list)
        {
            for (var i = 0; i < colValueCount; i++) tempValueArr[i] += item.Values[i];
            var max = item.Values.Max();
            if (max > maxValue) maxValue = max;
        }

        if (DataMaximum > 0) maxValue = DataMaximum;
        else if (IsStack) maxValue = tempValueArr.Max();
        if (maxValue == 0) maxValue = 10;

        Maximum = CoverValue(maxValue);
        Median = CoverValue(maxValue / 2);
        Total = CoverValue(list.Sum(item => item.Values.Sum()));
        ColumnInfoList = BuildLegend(list, -1);
    }

    internal List<ChartColumnInfoModel> BuildLegend(List<ChartsDataModel> list, int colIndex) =>
        BuildLegend(list, colIndex < 0 ? null : [colIndex]);

    internal List<ChartColumnInfoModel> BuildLegend(List<ChartsDataModel> list, IReadOnlyCollection<int>? colIndices)
    {
        var result = new List<ChartColumnInfoModel>();
        double total = 0;

        foreach (var item in list)
        {
            double value;
            if (colIndices == null || colIndices.Count == 0)
            {
                value = item.Values.Sum();
            }
            else
            {
                value = 0;
                foreach (var index in colIndices)
                {
                    if (index >= 0 && index < item.Values.Length)
                        value += item.Values[index];
                }
            }
            if (value > 0)
            {
                result.Add(new ChartColumnInfoModel
                {
                    Color = item.Color,
                    Name = item.Name,
                    Icon = item.Icon,
                    Text = CoverValue(value) + Unit,
                    Value = value
                });
                total += value;
            }
        }

        result = result.OrderByDescending(x => x.Value).ToList();

        if (total > 0)
        {
            var totalName = Application.Current?.FindResource("Total") as string ?? "Total";
            result.Add(new ChartColumnInfoModel
            {
                Name = totalName,
                Text = CoverValue(total) + Unit,
                Color = "#FF8A8A8A"
            });
        }

        return result;
    }

    private void UpdateVisibility()
    {
        var list = Data?.ToList();
        var hasData = list != null && list.Count > 0 && list[0]?.Values != null && list[0].Values.Length > 0;
        if (_emptyDataView != null) _emptyDataView.IsVisible = !hasData;
        if (_chartBorder != null) _chartBorder.IsVisible = hasData;
    }

    internal string CoverValue(double value) =>
        DataValueType == ChartDataValueType.Seconds ? Time.ToString((int)value) : value.ToString();
}

public class ColumnChartCanvas : Control
{
    private ColumnChart? _owner;
    private int _hoverColumnIndex = -1;
    private double _columnWidth;
    private int _columnCount;
    private readonly Dictionary<int, List<ChartColumnInfoModel>> _columnPopupData = new();
    private bool _isLegendDefault = true;
    private bool _isPointerDown;
    private int _dragStartIndex = -1;
    private int _dragCurrentIndex = -1;
    private bool _dragAdditive;
    private bool _dragMoved;
    private List<int> _dragBaseSelection = [];

    private const double UnselectedColumnOpacity = 0.32;
    private const double HoverBarLiftOpacity = 0.16;

    private const double BandRadius = 8;
    private const double BandInset = 2;
    private const double SelectedHaloWidth = 3;
    private const double HoverHaloWidth = 2.5;
    private const double BandLineWidth = 1;

    private const double FallbackHoverFillOpacity = 0.08;
    private const double FallbackSelectedFillOpacity = 0.18;
    private const double FallbackHoverHaloOpacity = 0.3;
    private const double FallbackHoverStrokeOpacity = 0.55;
    private const double FallbackSelectedHaloOpacity = 0.35;
    private const double FallbackSelectedStrokeOpacity = 0.6;

    internal void SetOwner(ColumnChart owner) => _owner = owner;

    internal void ResetInteractionState()
    {
        _hoverColumnIndex = -1;
        _isLegendDefault = true;
    }

    internal void SyncSelectionLegend()
    {
        if (_owner == null) return;
        var selected = GetSelectedIndices();
        if (selected.Count > 0)
        {
            UpdateLegendForSelection(selected);
        }
        else if (!_isLegendDefault)
        {
            RestoreDefaultLegend();
        }
    }

    private List<int> GetSelectedIndices()
    {
        if (_owner == null) return [];
        if (_owner.IsMultiSelect)
        {
            if (_owner.ColumnSelectedIndices == null) return [];
            return _owner.ColumnSelectedIndices
                .Where(index => index >= 0)
                .Distinct()
                .OrderBy(index => index)
                .ToList();
        }
        return _owner.ColumnSelectedIndex >= 0 ? [_owner.ColumnSelectedIndex] : [];
    }

    private bool HasSelection() => GetSelectedIndices().Count > 0;

    protected override Size MeasureOverride(Size availableSize)
    {
        var width = double.IsInfinity(availableSize.Width) ? 0 : availableSize.Width;
        var height = double.IsInfinity(availableSize.Height) ? 0 : availableSize.Height;
        return new Size(width, height);
    }

    protected override Size ArrangeOverride(Size finalSize)
    {
        var result = base.ArrangeOverride(finalSize);
        InvalidateVisual();
        return result;
    }

    public override void Render(DrawingContext context)
    {
        base.Render(context);

        if (_owner?.Data == null) return;

        var list = _owner.Data.ToList();
        if (list.Count == 0) return;

        var firstData = list[0];
        if (firstData?.Values == null || firstData.Values.Length == 0) return;

        var width = Bounds.Width;
        var height = Bounds.Height;
        if (width <= 0 || height <= 0) return;

        context.FillRectangle(new SolidColorBrush(Colors.Transparent), new Rect(0, 0, width, height));

        var colValueCount = firstData.Values.Length;
        var tempValueArr = new double[colValueCount];
        double maxValue = 0;

        foreach (var item in list)
        {
            for (var i = 0; i < colValueCount; i++) tempValueArr[i] += item.Values[i];
            var max = item.Values.Max();
            if (max > maxValue) maxValue = max;
        }

        var dataMaximum = _owner.DataMaximum;
        if (dataMaximum > 0) maxValue = dataMaximum;
        else if (_owner.IsStack) maxValue = tempValueArr.Max();
        if (maxValue == 0) maxValue = 10;

        var columns = firstData.Values.Length;
        _columnCount = columns;
        var margin = 5;
        if (columns <= 7) margin = 25;
        else if (columns <= 12) margin = 15;
        else if (columns >= 20) margin = 2;

        const double colNameHeight = 25;
        const double colNameBottomMargin = 3;
        var chartHeight = height - colNameHeight - colNameBottomMargin;
        _columnWidth = width / columns;
        var colValueRectWidth = width / columns - margin * 2;
        if (colValueRectWidth <= 0) colValueRectWidth = 1;
        if (chartHeight <= 0) chartHeight = 1;

        var columnNames = firstData.ColumnNames;
        var themeColorStr = Application.Current?.FindResource("ThemeColor")?.ToString() ?? StateData.ThemeColor;
        var subTextBrush = new SolidColorBrush(Color.Parse("#FF8A8A8A"));
        var themeColor = Color.Parse(themeColorStr);

        var selectedSet = new HashSet<int>();
        if (_owner.IsCanColumnSelect)
        {
            if (_owner.IsMultiSelect)
            {
                if (_owner.ColumnSelectedIndices != null)
                {
                    foreach (var index in _owner.ColumnSelectedIndices)
                    {
                        if (index >= 0 && index < columns)
                            selectedSet.Add(index);
                    }
                }
            }
            else if (_owner.ColumnSelectedIndex >= 0 && _owner.ColumnSelectedIndex < columns)
            {
                selectedSet.Add(_owner.ColumnSelectedIndex);
            }
        }
        var hasSelection = selectedSet.Count > 0;
        var hoverIndex = _hoverColumnIndex >= 0 && _hoverColumnIndex < columns ? _hoverColumnIndex : -1;

        var hoverFill = TryGetBrush("ListItemHoverBrush")
                        ?? new SolidColorBrush(themeColor) { Opacity = FallbackHoverFillOpacity };
        var selectedFill = TryGetBrush("NavSelectedGlassBrush")
                           ?? new SolidColorBrush(themeColor) { Opacity = FallbackSelectedFillOpacity };
        var selectedHoverFill = TryGetBrush("NavSelectedGlassBrush", 1.25) ?? selectedFill;
        var hoverHalo = TryGetBrush("NavSelectedGlassBorderBrush", 0.9)
                        ?? new SolidColorBrush(themeColor) { Opacity = FallbackHoverHaloOpacity };
        var hoverStroke = TryGetBrush("NavSelectedGlassBorderBrush", 1.6)
                          ?? new SolidColorBrush(themeColor) { Opacity = FallbackHoverStrokeOpacity };
        var selectedHalo = TryGetBrush("NavSelectedGlassBorderBrush")
                           ?? new SolidColorBrush(themeColor) { Opacity = FallbackSelectedHaloOpacity };
        var selectedStroke = TryGetBrush("NavSelectedGlassBorderBrush", 1.7)
                             ?? new SolidColorBrush(themeColor) { Opacity = FallbackSelectedStrokeOpacity };

        _columnPopupData.Clear();

        if (hoverIndex >= 0 && !selectedSet.Contains(hoverIndex))
            FillColumnBand(context, hoverIndex, height, hoverFill);
        if (hasSelection)
        {
            foreach (var index in selectedSet)
                FillColumnBand(context, index, height, index == hoverIndex ? selectedHoverFill : selectedFill);
        }

        // 绘制列名
        for (var i = 0; i < columns; i++)
        {
            var colName = columnNames != null && columnNames.Length > 0
                ? columnNames[i]
                : (i + _owner.NameIndexStart).ToString();

            var isSelected = selectedSet.Contains(i);
            var isHovered = i == hoverIndex;
            var nameBrush = isSelected || isHovered ? new SolidColorBrush(themeColor) : subTextBrush;
            var formattedText = CreateFormattedText(colName, 12, nameBrush,
                isSelected ? FontWeight.Bold : FontWeight.Normal);
            var textX = i * _columnWidth + (_columnWidth - formattedText.Width) / 2;
            var textY = height - colNameBottomMargin - formattedText.Height;
            context.DrawText(formattedText, new Point(textX, textY));
        }

        // 绘制柱子
        var hoverBarRects = new List<Rect>();
        var barRadius = !_owner.IsStack ? 4 : 0;

        for (var i = 0; i < columns; i++)
        {
            var valuesPopupList = new List<ChartColumnInfoModel>();
            double currentBottom = colNameHeight;

            foreach (var item in list)
            {
                var colColorStr = item.Color ?? themeColorStr;
                var value = item.Values[i];
                if (value > 0)
                {
                    var rectHeight = value / maxValue * chartHeight;
                    var rectX = i * _columnWidth + margin;
                    var rectY = height - currentBottom - rectHeight;

                    var color = Color.Parse(colColorStr);
                    var brush = new SolidColorBrush(color)
                    {
                        Opacity = hasSelection && !selectedSet.Contains(i) ? UnselectedColumnOpacity : 1
                    };
                    var barRect = new Rect(rectX, rectY, colValueRectWidth, rectHeight);
                    context.DrawRectangle(brush, null, barRect, barRadius, barRadius);

                    if (i == hoverIndex)
                        hoverBarRects.Add(barRect);

                    valuesPopupList.Add(new ChartColumnInfoModel
                    {
                        Color = item.Color,
                        Name = item.Name,
                        Icon = item.Icon,
                        Text = _owner.CoverValue(value) + _owner.Unit,
                        Value = value
                    });

                    if (_owner.IsStack)
                        currentBottom += rectHeight;
                }
            }

            _columnPopupData[i] = valuesPopupList;
        }

        if (hoverBarRects.Count > 0)
        {
            var liftBrush = new SolidColorBrush(Colors.White) { Opacity = HoverBarLiftOpacity };
            foreach (var barRect in hoverBarRects)
                context.DrawRectangle(liftBrush, null, barRect, barRadius, barRadius);
        }

        // 绘制参考线
        var grayBrush = new SolidColorBrush(Color.Parse("#FF8A8A8A"));

        DrawRefLine(context, _owner.Maximum, chartHeight, colNameBottomMargin, width, grayBrush);
        var midY = chartHeight / 2 + colNameBottomMargin;
        DrawRefLine(context, _owner.Median, chartHeight, midY, width, grayBrush);
        var avg = tempValueArr.Average();
        var avgText = _owner.CoverValue(avg);
        var avgY = chartHeight - (avg / maxValue * chartHeight) + colNameBottomMargin;
        DrawRefLine(context, avgText, chartHeight, avgY, width, new SolidColorBrush(themeColor));

        if (hasSelection)
        {
            foreach (var index in selectedSet)
                StrokeColumnBand(context, index, height, selectedHalo, SelectedHaloWidth, selectedStroke);
        }
        if (hoverIndex >= 0 && !selectedSet.Contains(hoverIndex))
            StrokeColumnBand(context, hoverIndex, height, hoverHalo, HoverHaloWidth, hoverStroke);
    }

    private void FillColumnBand(DrawingContext context, int colIndex, double height, IBrush fill)
    {
        var rect = GetColumnBandRect(colIndex, height);
        if (rect == null) return;
        var radius = GetBandRadius(rect.Value);
        context.DrawRectangle(fill, null, rect.Value, radius, radius);
    }

    private void StrokeColumnBand(DrawingContext context, int colIndex, double height, IBrush halo,
        double haloWidth, IBrush line)
    {
        var rect = GetColumnBandRect(colIndex, height);
        if (rect == null) return;
        var radius = GetBandRadius(rect.Value);
        if (haloWidth > 0)
            context.DrawRectangle(null, new Pen(halo, haloWidth), rect.Value, radius, radius);
        context.DrawRectangle(null, new Pen(line, BandLineWidth), rect.Value, radius, radius);
    }

    private static SolidColorBrush? TryGetBrush(string resourceKey, double opacityScale = 1)
    {
        try
        {
            if (Application.Current?.FindResource(resourceKey) is ISolidColorBrush brush)
                return new SolidColorBrush(brush.Color) { Opacity = Math.Min(1, brush.Opacity * opacityScale) };
        }
        catch
        {
        }

        return null;
    }

    private Rect? GetColumnBandRect(int colIndex, double height)
    {
        if (colIndex < 0 || colIndex >= _columnCount) return null;
        var w = _columnWidth - BandInset * 2;
        var h = height - BandInset * 2;
        if (w <= 0 || h <= 0) return null;
        return new Rect(colIndex * _columnWidth + BandInset, BandInset, w, h);
    }

    private static double GetBandRadius(Rect rect) =>
        Math.Min(BandRadius, Math.Min(rect.Width, rect.Height) / 2);

    private void DrawRefLine(DrawingContext context, string text, double chartHeight, double yFromTop, double canvasWidth, IBrush color)
    {
        if (string.IsNullOrEmpty(text)) return;

        var formattedText = CreateFormattedText(text, 12, color);
        var textX = canvasWidth - formattedText.Width;
        var textY = yFromTop - formattedText.Height / 2;

        if (textY < 0) textY = 0;
        if (textY + formattedText.Height > chartHeight + 5) textY = chartHeight + 5 - formattedText.Height;

        context.DrawText(formattedText, new Point(textX, textY));

        var dashPen = new Pen(color, 1.0, new DashStyle(new[] { 2.0, 5.0 }, 0));
        context.DrawLine(dashPen, new Point(5, yFromTop), new Point(canvasWidth - 5 - formattedText.Width, yFromTop));
    }

    private static FormattedText CreateFormattedText(string text, double size, IBrush foreground,
        FontWeight? fontWeight = null)
    {
        return new FormattedText(
            text,
            SystemLanguage.CurrentCultureInfo ?? CultureInfo.CurrentCulture,
            FlowDirection.LeftToRight,
            new Typeface(FontFamily.Default, FontStyle.Normal, fontWeight ?? FontWeight.Normal),
            size,
            foreground);
    }

    protected override void OnPointerMoved(PointerEventArgs e)
    {
        base.OnPointerMoved(e);
        if (_owner == null) return;

        if (_isPointerDown)
        {
            if (_columnCount > 0)
            {
                var dragPos = e.GetPosition(this);
                var dragIndex = (int)(dragPos.X / _columnWidth);
                if (dragIndex < 0) dragIndex = 0;
                else if (dragIndex >= _columnCount) dragIndex = _columnCount - 1;
                if (dragIndex != _dragCurrentIndex)
                {
                    _dragCurrentIndex = dragIndex;
                    _dragMoved = true;
                    ApplyDragSelection();
                }
            }
            if (_owner.IsShowValuesPopup) _owner.IsShowValuesPopup = false;
            if (_hoverColumnIndex >= 0) ClearHover();
            return;
        }

        var pos = e.GetPosition(this);
        var colIndex = (int)(pos.X / _columnWidth);

        if (colIndex < 0 || colIndex >= _columnCount)
        {
            if (_hoverColumnIndex >= 0)
            {
                ClearHover();
                if (!HasSelection() && !_isLegendDefault)
                    RestoreDefaultLegend();
                _owner.IsShowValuesPopup = false;
            }
            return;
        }

        var hasData = _columnPopupData.TryGetValue(colIndex, out var valuesPopupList) && valuesPopupList.Count > 0;

        if (colIndex != _hoverColumnIndex)
        {
            ClearHover();
            _hoverColumnIndex = colIndex;
            InvalidateVisual();

            if (hasData)
            {
                var popupList = new List<ChartColumnInfoModel>(valuesPopupList);
                var total = popupList.Sum(x => x.Value);
                if (total > 0)
                {
                    var totalName = Application.Current?.FindResource("Total") as string ?? "Total";
                    popupList.Add(new ChartColumnInfoModel
                    {
                        Name = totalName,
                        Text = _owner.CoverValue(total) + _owner.Unit,
                        Color = "#FF8A8A8A"
                    });
                }
                _owner.ColumnValuesInfoList = popupList;

                var colCenterX = colIndex * _columnWidth + _columnWidth / 2;
                var canvasCenterX = Bounds.Width / 2;
                _owner.ValuesPopupHorizontalOffset = colCenterX - canvasCenterX;
                _owner.ValuesPopupPlacementTarget = this;

                if (!_owner.IsShowValuesPopup)
                    _owner.IsShowValuesPopup = true;

                if (!HasSelection())
                    UpdateLegendForColumn(colIndex);
            }
            else
            {
                _owner.IsShowValuesPopup = false;
                // 只在图例不是默认状态时才恢复，避免重复更新
                if (!HasSelection() && !_isLegendDefault)
                    RestoreDefaultLegend();
            }
        }
    }

    protected override void OnPointerExited(PointerEventArgs e)
    {
        base.OnPointerExited(e);
        ClearHover();
        if (_owner != null)
        {
            _owner.IsShowValuesPopup = false;
            if (!HasSelection() && !_isLegendDefault)
                RestoreDefaultLegend();
        }
    }

    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        base.OnPointerPressed(e);
        if (_owner == null) return;
        if (!e.GetCurrentPoint(this).Properties.IsLeftButtonPressed) return;

        var pos = e.GetPosition(this);
        var colIndex = (int)(pos.X / _columnWidth);
        var isValidColumn = colIndex >= 0 && colIndex < _columnCount;

        if (!isValidColumn)
        {
            if (_owner.IsCanColumnSelect)
            {
                if (_owner.IsMultiSelect)
                {
                    if ((_owner.ColumnSelectedIndices?.Count ?? 0) > 0)
                        _owner.ColumnSelectedIndices = [];
                }
                else if (_owner.ColumnSelectedIndex >= 0)
                {
                    _owner.ColumnSelectedIndex = -1;
                }
            }
            return;
        }

        if (!_owner.IsCanColumnSelect) return;

        if (!_owner.IsMultiSelect)
        {
            _owner.ColumnSelectedIndex = _owner.ColumnSelectedIndex == colIndex ? -1 : colIndex;
            return;
        }

        _isPointerDown = true;
        _dragStartIndex = colIndex;
        _dragCurrentIndex = colIndex;
        _dragAdditive = e.KeyModifiers.HasFlag(KeyModifiers.Control) || e.KeyModifiers.HasFlag(KeyModifiers.Meta);
        _dragMoved = false;
        _dragBaseSelection = GetSelectedIndices();
        e.Pointer.Capture(this);
        e.Handled = true;
    }

    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        base.OnPointerReleased(e);
        if (!_isPointerDown) return;

        if (!_dragMoved && _owner != null && _dragStartIndex >= 0 && _dragStartIndex < _columnCount)
            ApplyClickSelection(_dragStartIndex, _dragAdditive);

        ResetDragState();
        e.Pointer.Capture(null);
    }

    protected override void OnPointerCaptureLost(PointerCaptureLostEventArgs e)
    {
        base.OnPointerCaptureLost(e);
        if (_isPointerDown)
            ResetDragState();
    }

    private void ApplyClickSelection(int colIndex, bool additive)
    {
        if (_owner == null) return;

        if (additive)
        {
            var selected = _dragBaseSelection.Where(index => index >= 0 && index < _columnCount).ToList();
            if (!selected.Remove(colIndex))
                selected.Add(colIndex);
            selected.Sort();
            _owner.ColumnSelectedIndices = selected;
            return;
        }

        var current = GetSelectedIndices();
        if (current.Count == 1 && current[0] == colIndex)
            _owner.ColumnSelectedIndices = [];
        else
            _owner.ColumnSelectedIndices = [colIndex];
    }

    private void ApplyDragSelection()
    {
        if (_owner == null) return;

        var start = Math.Min(_dragStartIndex, _dragCurrentIndex);
        var end = Math.Max(_dragStartIndex, _dragCurrentIndex);
        var selected = new HashSet<int>();
        if (_dragAdditive)
        {
            foreach (var index in _dragBaseSelection)
            {
                if (index >= 0 && index < _columnCount)
                    selected.Add(index);
            }
        }
        for (var i = start; i <= end; i++)
        {
            if (i >= 0 && i < _columnCount)
                selected.Add(i);
        }
        _owner.ColumnSelectedIndices = selected.OrderBy(index => index).ToList();
    }

    private void ResetDragState()
    {
        _isPointerDown = false;
        _dragStartIndex = -1;
        _dragCurrentIndex = -1;
        _dragAdditive = false;
        _dragMoved = false;
        _dragBaseSelection = [];
    }

    private void UpdateLegendForSelection(List<int> selectedIndices)
    {
        if (_owner == null) return;
        var list = _owner.Data?.ToList();
        if (list == null || list.Count == 0) return;
        _owner.ColumnInfoList = _owner.BuildLegend(list, selectedIndices);
        _isLegendDefault = false;
    }

    private void UpdateLegendForColumn(int colIndex)
    {
        UpdateLegendForSelection([colIndex]);
    }

    private void RestoreDefaultLegend()
    {
        _owner?.UpdateComputedValues();
        _isLegendDefault = true;
    }

    private void ClearHover()
    {
        if (_hoverColumnIndex >= 0)
        {
            _hoverColumnIndex = -1;
            InvalidateVisual();
        }
    }
}
