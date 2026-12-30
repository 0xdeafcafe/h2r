import UIKit

/// What an app shows while the person's computer sends the game: what comes,
/// how much of it is here, and what the game waits for. With nothing on its
/// way, what to do.
final class HeldView: UIView {
    private let title = UILabel()
    private let bar = UIProgressView(progressViewStyle: .default)
    private let level = UILabel()
    private let much = UILabel()
    private let notes = UILabel()
    private let amounts: UIStackView
    private let waits = UIActivityIndicatorView(style: .medium)
    private let all: UIStackView

    private static let accent = UIColor(red: 0.33, green: 0.67, blue: 1, alpha: 1)
    private static let dim = UIColor(white: 0.63, alpha: 1)

    /// On a television the sizes are for three metres away.
    private static let far = UIDevice.current.userInterfaceIdiom == .tv

    override init(frame: CGRect) {
        amounts = UIStackView(arrangedSubviews: [level, much])
        all = UIStackView(arrangedSubviews: [title, bar, amounts, waits, notes])
        super.init(frame: frame)
        let far = Self.far
        title.font = .systemFont(ofSize: far ? 56 : 24, weight: .semibold)
        title.textColor = .white
        level.font = .systemFont(ofSize: far ? 34 : 16, weight: .medium)
        level.textColor = .white
        much.font = .monospacedDigitSystemFont(ofSize: far ? 34 : 16, weight: .regular)
        much.textColor = Self.dim
        much.textAlignment = .right
        much.setContentCompressionResistancePriority(.required, for: .horizontal)
        notes.font = .systemFont(ofSize: far ? 30 : 15)
        notes.textColor = Self.dim
        for label in [title, notes] {
            label.numberOfLines = 0
            label.textAlignment = .center
        }
        bar.progressTintColor = Self.accent
        bar.trackTintColor = UIColor(white: 0.2, alpha: 1)
        waits.color = Self.accent
        amounts.distribution = .fill

        all.axis = .vertical
        all.alignment = .center
        all.spacing = far ? 24 : 12
        all.setCustomSpacing(far ? 56 : 24, after: title)
        all.setCustomSpacing(far ? 56 : 24, after: amounts)
        all.setCustomSpacing(far ? 40 : 20, after: waits)
        all.translatesAutoresizingMaskIntoConstraints = false
        addSubview(all)
        let width = bar.widthAnchor.constraint(equalToConstant: far ? 1000 : 420)
        width.priority = .defaultHigh
        NSLayoutConstraint.activate([
            all.topAnchor.constraint(equalTo: topAnchor),
            all.bottomAnchor.constraint(equalTo: bottomAnchor),
            all.leadingAnchor.constraint(equalTo: leadingAnchor),
            all.trailingAnchor.constraint(equalTo: trailingAnchor),
            width,
            bar.widthAnchor.constraint(lessThanOrEqualTo: all.widthAnchor),
            amounts.widthAnchor.constraint(equalTo: bar.widthAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not made from a file")
    }

    /// The game starts, and has no picture yet.
    func starts() {
        show("Starting Halo 2", share: -1)
        isHidden = false
    }

    /// `parts` as h2host_link_held gives them; `share` of it is here, below 0
    /// when nothing comes.
    func show(_ parts: String, share: Float) {
        var parts = parts.components(separatedBy: "\t")
        parts += Array(repeating: "", count: max(0, 4 - parts.count))
        title.text = parts[0]
        level.text = parts[1]
        much.text = parts[2]
        notes.text = parts[3]
        notes.isHidden = parts[3].isEmpty
        let comes = share >= 0
        bar.isHidden = !comes
        amounts.isHidden = !comes || (parts[1].isEmpty && parts[2].isEmpty)
        let gap: CGFloat = Self.far ? 56 : 24
        all.setCustomSpacing(amounts.isHidden ? gap : gap / 2, after: bar)
        waits.isHidden = comes
        if comes {
            waits.stopAnimating()
            bar.setProgress(share, animated: share > bar.progress)
        } else {
            waits.startAnimating()
        }
    }
}
