import AppKit

/// The autocomplete suggestion under the caret: the words, and the key that takes them. It never
/// takes focus or clicks, and screen sharing leaves it out, as the indicator.
@MainActor
final class SuggestionPanel {
  static let shared = SuggestionPanel()

  private static let padding = NSSize(width: 8, height: 4)
  private static let gap: CGFloat = 4
  private static let maxWidth: CGFloat = 480

  private var panel: NSPanel?
  private let label = NSTextField(labelWithString: "")

  func show(_ text: String, key: String, caret: NSRect?) {
    guard !text.isEmpty else {
      panel?.orderOut(nil)
      return
    }
    let panel = self.panel ?? makePanel()
    self.panel = panel
    label.attributedStringValue = Self.styled(text, key: key)
    let fitting = label.intrinsicContentSize
    let size = NSSize(
      width: min(ceil(fitting.width), Self.maxWidth) + 2 * Self.padding.width,
      height: ceil(fitting.height) + 2 * Self.padding.height)
    panel.setContentSize(size)
    label.frame = NSRect(origin: .zero, size: size).insetBy(
      dx: Self.padding.width, dy: Self.padding.height)
    panel.setFrameOrigin(Self.origin(size: size, caret: caret))
    panel.orderFrontRegardless()
  }

  private static func styled(_ text: String, key: String) -> NSAttributedString {
    let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
    let styled = NSMutableAttributedString(
      string: text.trimmingCharacters(in: .whitespaces),
      attributes: [.font: font, .foregroundColor: NSColor.labelColor])
    if !key.isEmpty {
      styled.append(
        NSAttributedString(
          string: "  \(key)",
          attributes: [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.secondaryLabelColor,
          ]))
    }
    return styled
  }

  /// Under the caret, or above it at the screen's foot; at the foot of the screen in use where
  /// the field doesn't say where its caret is.
  private static func origin(size: NSSize, caret: NSRect?) -> NSPoint {
    let screen =
      caret.flatMap { caret in
        NSScreen.screens.first { $0.frame.intersects(caret.insetBy(dx: -1, dy: -1)) }
      }
      ?? NSScreen.main
    let area = screen?.visibleFrame ?? .zero
    guard let caret else {
      return NSPoint(x: area.midX - size.width / 2, y: area.minY + 24)
    }
    let below = caret.minY - gap - size.height
    return NSPoint(
      x: max(area.minX, min(caret.minX, area.maxX - size.width)),
      y: below >= area.minY ? below : caret.maxY + gap)
  }

  private func makePanel() -> NSPanel {
    let panel = HudPanel()
    let background = NSVisualEffectView()
    background.material = .popover
    background.state = .active
    background.wantsLayer = true
    background.layer?.cornerRadius = 6
    background.layer?.masksToBounds = true
    label.lineBreakMode = .byTruncatingTail
    label.maximumNumberOfLines = 1
    background.addSubview(label)
    panel.contentView = background
    panel.hasShadow = true
    return panel
  }
}
