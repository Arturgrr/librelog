import Combine
import Foundation

final class FloatingBarViewModel: ObservableObject {
  @Published var amplitude: Double = 0
  @Published var status: FloatingBarStatus = .recording
  @Published var colorScheme: FloatingBarColorScheme = .dark
  @Published var isExpanded: Bool = false
  /// The pointer rests on the bar, which opens the transcript until it leaves.
  var isPeeking = false
  @Published var liveCaptionToggleVisible: Bool = false
  @Published var title: String = "Live transcript"
  @Published var transcriptBubbles: [FloatingTranscriptBubblePayload] = []
  @Published var transcriptNotice: String?
  @Published var labels = FloatingBarLabels()
  @Published var placement: FloatingControlPlacement.Layout?
}
