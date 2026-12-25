using Avalonia;
using Avalonia.Controls;
using Avalonia.Media;
using Avalonia.VisualTree;
using Taix.Client.ViewModels;

namespace Taix.Client.Views;

public partial class ChartPage : UserControl
{
    private const double GuideEdgeMargin = 20;

    private readonly TranslateTransform _guideTransform = new();
    private ScrollViewer? _hostScrollViewer;

    public ChartPage()
    {
        InitializeComponent();
        DataContext = ServiceLocator.GetRequiredService<ChartPageViewModel>();

        MultiSelectGuide.RenderTransform = _guideTransform;
        MultiSelectGuide.SizeChanged += (_, _) => UpdateGuidePosition();
        ChartPageRoot.SizeChanged += (_, _) => UpdateGuidePosition();
        Loaded += (_, _) => AttachHostScrollViewer();
    }

    protected override void OnAttachedToVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnAttachedToVisualTree(e);
        AttachHostScrollViewer();
    }

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        DetachHostScrollViewer();
        base.OnDetachedFromVisualTree(e);
    }

    private void AttachHostScrollViewer()
    {
        var scrollViewer = this.FindAncestorOfType<ScrollViewer>();
        if (ReferenceEquals(scrollViewer, _hostScrollViewer)) return;

        DetachHostScrollViewer();
        _hostScrollViewer = scrollViewer;
        if (_hostScrollViewer == null) return;

        _hostScrollViewer.ScrollChanged += OnHostScrollChanged;
        _hostScrollViewer.SizeChanged += OnHostSizeChanged;
        UpdateGuidePosition();
    }

    private void DetachHostScrollViewer()
    {
        if (_hostScrollViewer == null) return;

        _hostScrollViewer.ScrollChanged -= OnHostScrollChanged;
        _hostScrollViewer.SizeChanged -= OnHostSizeChanged;
        _hostScrollViewer = null;
    }

    private void OnHostScrollChanged(object? sender, ScrollChangedEventArgs e)
    {
        UpdateGuidePosition();
    }

    private void OnHostSizeChanged(object? sender, SizeChangedEventArgs e)
    {
        UpdateGuidePosition();
    }

    private void UpdateGuidePosition()
    {
        if (_hostScrollViewer == null)
        {
            _guideTransform.Y = 0;
            return;
        }

        var guideHeight = MultiSelectGuide.Bounds.Height;
        if (guideHeight <= 0)
        {
            _guideTransform.Y = 0;
            return;
        }

        var origin = this.TranslatePoint(new Point(0, 0), ChartPageRoot) ?? new Point();
        var viewportBottom = origin.Y + _hostScrollViewer.Offset.Y + _hostScrollViewer.Viewport.Height;
        var top = viewportBottom - guideHeight - GuideEdgeMargin;

        var maxTop = ChartPageRoot.Bounds.Height - guideHeight;
        if (top > maxTop) top = maxTop;
        if (top < 0) top = 0;

        _guideTransform.Y = top;
    }
}
