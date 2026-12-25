using System;
using System.Collections;
using System.Linq;
using System.Windows.Input;
using Avalonia;
using Avalonia.Controls.Primitives;
using Taix.Client.Foundation;
using Taix.Client.Servicers.Interfaces;

namespace Taix.Client.Controls.Guide;

public class FeatureGuide : TemplatedControl
{
    public static readonly StyledProperty<string> GuideIdProperty =
        AvaloniaProperty.Register<FeatureGuide, string>(nameof(GuideId), string.Empty);

    public static readonly StyledProperty<string> TitleProperty =
        AvaloniaProperty.Register<FeatureGuide, string>(nameof(Title), string.Empty);

    public static readonly StyledProperty<string> DescriptionProperty =
        AvaloniaProperty.Register<FeatureGuide, string>(nameof(Description), string.Empty);

    public static readonly StyledProperty<string> ConfirmTextProperty =
        AvaloniaProperty.Register<FeatureGuide, string>(nameof(ConfirmText), string.Empty);

    public static readonly StyledProperty<object?> TriggerProperty =
        AvaloniaProperty.Register<FeatureGuide, object?>(nameof(Trigger));

    public static readonly StyledProperty<bool> IsOpenProperty =
        AvaloniaProperty.Register<FeatureGuide, bool>(nameof(IsOpen));

    public static readonly StyledProperty<ICommand?> ConfirmCommandProperty =
        AvaloniaProperty.Register<FeatureGuide, ICommand?>(nameof(ConfirmCommand));

    private IGuideService? _guideService;

    public FeatureGuide()
    {
        ConfirmCommand = AsyncRelayCommand.Create(Confirm);
    }

    protected override Type StyleKeyOverride => typeof(FeatureGuide);

    public string GuideId { get => GetValue(GuideIdProperty); set => SetValue(GuideIdProperty, value); }
    public string Title { get => GetValue(TitleProperty); set => SetValue(TitleProperty, value); }
    public string Description { get => GetValue(DescriptionProperty); set => SetValue(DescriptionProperty, value); }
    public string ConfirmText { get => GetValue(ConfirmTextProperty); set => SetValue(ConfirmTextProperty, value); }
    public object? Trigger { get => GetValue(TriggerProperty); set => SetValue(TriggerProperty, value); }
    public bool IsOpen { get => GetValue(IsOpenProperty); private set => SetValue(IsOpenProperty, value); }
    public ICommand? ConfirmCommand { get => GetValue(ConfirmCommandProperty); private set => SetValue(ConfirmCommandProperty, value); }

    protected override void OnPropertyChanged(AvaloniaPropertyChangedEventArgs change)
    {
        base.OnPropertyChanged(change);
        if (change.Property == TriggerProperty)
        {
            if (HasTrigger(change.NewValue))
                TryOpen();
        }
        else if (change.Property == GuideIdProperty)
        {
            _guideService = null;
            if (HasTrigger(Trigger))
                TryOpen();
        }
    }

    private static bool HasTrigger(object? value)
    {
        return value switch
        {
            null => false,
            bool boolean => boolean,
            string text => !string.IsNullOrEmpty(text),
            ICollection collection => collection.Count > 0,
            IEnumerable enumerable => enumerable.Cast<object?>().Any(),
            _ => true
        };
    }

    private IGuideService? GuideService
    {
        get
        {
            if (_guideService != null) return _guideService;
            try
            {
                _guideService = ServiceLocator.GetService<IGuideService>();
            }
            catch
            {
                _guideService = null;
            }
            return _guideService;
        }
    }

    protected override void OnAttachedToVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnAttachedToVisualTree(e);
        if (HasTrigger(Trigger))
            TryOpen();
    }

    private void TryOpen()
    {
        if (IsOpen) return;
        var guideId = GuideId;
        if (string.IsNullOrEmpty(guideId)) return;
        if (GuideService?.IsDismissed(guideId) == true) return;
        IsOpen = true;
    }

    private void Confirm()
    {
        if (!IsOpen) return;
        IsOpen = false;
        var guideId = GuideId;
        if (!string.IsNullOrEmpty(guideId))
            GuideService?.MarkDismissed(guideId);
    }
}
