namespace Taix.Client.Servicers.Interfaces;

public interface IGuideService
{
    bool IsDismissed(string guideId);
    void MarkDismissed(string guideId);
}
