import SwiftUI
import UIKit

/// Text that a part of can be selected, to copy, look up or share: SwiftUI's
/// `.textSelection` on the phone only copies a `Text` whole, from a menu on a
/// long press. A text view that cannot be edited, drawn as `Text` would be:
/// in the font around it, or the one it is given, inline styling and links
/// kept.
struct SelectableText: UIViewRepresentable {
    let text: AttributedString
    /// The style it is set in; the font around it when nil.
    var style: UIFont.TextStyle?
    var weight: UIFont.Weight?

    init(_ text: AttributedString, style: UIFont.TextStyle? = nil, weight: UIFont.Weight? = nil) {
        self.text = text
        self.style = style
        self.weight = weight
    }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.isSelectable = true
        view.isScrollEnabled = false
        view.backgroundColor = .clear
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        view.tintColor = UIColor(Color.accentColor)
        view.delegate = context.coordinator
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.openURL = context.environment.openURL
        let key = Key(text: text, style: style ?? Self.style(of: context.environment.font),
                      weight: weight, size: context.environment.dynamicTypeSize)
        // Only when it changed: setting it again drops the selection, and
        // the view around it is drawn again for much else.
        guard key != context.coordinator.key else { return }
        context.coordinator.key = key
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(key.size))
        var font = UIFont.preferredFont(forTextStyle: key.style, compatibleWith: traits)
        if let weight {
            font = UIFont(descriptor: font.fontDescriptor.addingAttributes([.traits: [UIFontDescriptor.TraitKey.weight: weight]]),
                          size: font.pointSize)
        }
        view.attributedText = Self.converted(text, font: font, color: UIColor(Color.ink))
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView view: UITextView, context: Context) -> CGSize? {
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil }
        let size = view.sizeThatFits(CGSize(width: width ?? .greatestFiniteMagnitude, height: .greatestFiniteMagnitude))
        return CGSize(width: width ?? ceil(size.width), height: ceil(size.height))
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    struct Key: Equatable {
        let text: AttributedString
        let style: UIFont.TextStyle
        let weight: UIFont.Weight?
        let size: DynamicTypeSize
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var key: Key?
        var openURL: OpenURLAction?

        /// A link opens the way it would from `Text`: through the
        /// environment, where a path's link downloads it.
        func textView(_ textView: UITextView, primaryActionFor textItem: UITextItem,
                      defaultAction: UIAction) -> UIAction? {
            guard case let .link(url) = textItem.content, let openURL else { return defaultAction }
            return UIAction { _ in openURL(url) }
        }
    }

    /// The style for a font set with `.font`, for the ones there are; body
    /// for any other.
    static func style(of font: Font?) -> UIFont.TextStyle {
        switch font {
        case .largeTitle?: .largeTitle
        case .title?: .title1
        case .title2?: .title2
        case .title3?: .title3
        case .headline?: .headline
        case .subheadline?: .subheadline
        case .callout?: .callout
        case .footnote?: .footnote
        case .caption?: .caption1
        case .caption2?: .caption2
        default: .body
        }
    }

    /// Markdown's inline styling as UIKit's attributes: bold, italic, code,
    /// struck through, and links.
    static func converted(_ text: AttributedString, font: UIFont, color: UIColor) -> NSAttributedString {
        let out = NSMutableAttributedString()
        for run in text.runs {
            let intent = run.inlinePresentationIntent ?? []
            var runFont = intent.contains(.code)
                ? UIFont.monospacedSystemFont(ofSize: font.pointSize, weight: .regular)
                : font
            var traits = runFont.fontDescriptor.symbolicTraits
            if intent.contains(.stronglyEmphasized) { traits.insert(.traitBold) }
            if intent.contains(.emphasized) { traits.insert(.traitItalic) }
            if traits != runFont.fontDescriptor.symbolicTraits,
               let descriptor = runFont.fontDescriptor.withSymbolicTraits(traits) {
                runFont = UIFont(descriptor: descriptor, size: runFont.pointSize)
            }
            var attributes: [NSAttributedString.Key: Any] = [.font: runFont, .foregroundColor: color]
            if intent.contains(.strikethrough) {
                attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let link = run.link { attributes[.link] = link }
            out.append(NSAttributedString(string: String(text[run.range].characters), attributes: attributes))
        }
        boxes(in: out, font: font, color: color)
        return out
    }

    /// A task list's ballot boxes (`MarkdownText.ticked`) drawn as one pair of
    /// symbols, at the size of the text: the font's two characters for them
    /// are of different sizes.
    private static func boxes(in text: NSMutableAttributedString, font: UIFont, color: UIColor) {
        let symbols = [("\u{2611}\u{FE0E}", "checkmark.square"), ("\u{2610}", "square")]
        for (character, symbol) in symbols {
            var at = (text.string as NSString).range(of: character)
            while at.location != NSNotFound {
                let image = UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(font: font))?
                    .withTintColor(color, renderingMode: .alwaysOriginal)
                let box = NSMutableAttributedString(attachment: NSTextAttachment(image: image ?? UIImage()))
                box.addAttribute(.font, value: font, range: NSRange(location: 0, length: box.length))
                text.replaceCharacters(in: at, with: box)
                let from = at.location + box.length
                at = (text.string as NSString).range(of: character, range: NSRange(location: from, length: text.length - from))
            }
        }
    }
}
