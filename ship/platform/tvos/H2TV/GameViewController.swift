import QuartzCore
import UIKit

/// A view whose layer is the CAMetalLayer wgpu renders into.
final class MetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    var metalLayer: CAMetalLayer { layer as! CAMetalLayer }
}

/// A gamepad drives the game's own keyboard. With only a Siri Remote,
/// GamepadViewController hands navigation to the system keyboard while
/// typing. The remote's Back button otherwise reaches the game as B.
final class GameViewController: GamepadViewController {
    private let metalView = MetalView()
    private var tv: OpaquePointer?
    private var link: CADisplayLink?
    private var drawableSize = CGSize.zero
    private let label = UILabel()
    private let coming = HeldView()
    private var waitingForDisc = false
    private var held: Timer?
    private var begins = false

    override func loadView() {
        view = metalView
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        h2host_link_begin(
            Bundle.main.bundlePath,
            FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].path, nil)
        label.textColor = .white
        label.numberOfLines = 0
        label.font = .systemFont(ofSize: 28)
        label.textAlignment = .center
        coming.isHidden = true
        coming.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(coming)
        label.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 80),
            label.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -80),
            label.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            coming.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 160),
            coming.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -160),
            coming.centerYAnchor.constraint(equalTo: view.centerYAnchor),
        ])
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(pause), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(resume), name: UIApplication.didBecomeActiveNotification, object: nil)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // A 4K game's targets are a sixth of the memory tvOS lets an app have:
        // it is drawn at 1440 lines at most, and the TV's own scaler does the rest.
        let native = view.window?.screen.nativeScale ?? UIScreen.main.nativeScale
        let lines = max(view.bounds.height * native, 1)
        let scale = native * min(1, 1440 / lines)
        let size = CGSize(width: view.bounds.width * scale, height: view.bounds.height * scale)
        guard size.width > 0, size.height > 0, size != drawableSize else { return }
        drawableSize = size
        metalView.contentScaleFactor = scale
        metalView.metalLayer.drawableSize = size
        if let tv {
            h2host_resize(tv, UInt32(size.width), UInt32(size.height))
        } else if !waitingForDisc {
            startWhenSent()
        }
    }

    /// Starts the game, once a paired computer has sent what it lacks.
    private func startWhenSent() {
        guard tv == nil, held == nil else { return }
        guard let words = h2host_link_held() else { return begin() }
        showHeld(words)
        // A device that sleeps closes the connection the files come over.
        UIApplication.shared.isIdleTimerDisabled = true
        held = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] timer in
            guard let self else { return timer.invalidate() }
            if let words = h2host_link_held() {
                self.showHeld(words)
                return
            }
            timer.invalidate()
            UIApplication.shared.isIdleTimerDisabled = false
            self.held = nil
            self.begin()
        }
    }

    /// What the computer sends, and how much of it is here.
    private func showHeld(_ words: UnsafePointer<CChar>) {
        coming.show(String(cString: words), share: h2host_link_share())
        coming.isHidden = false
    }

    /// Says that the game starts, and starts it once that is on the screen:
    /// starting holds this thread, and the first picture comes later still.
    private func begin() {
        guard tv == nil, !begins else { return }
        begins = true
        label.text = nil
        coming.starts()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
            guard let self else { return }
            self.begins = false
            self.start(self.drawableSize)
        }
    }

    private func start(_ size: CGSize) {
        let bundle = Bundle.main.bundlePath
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].path
        let layer = Unmanaged.passUnretained(metalView.metalLayer).toOpaque()
        // No Documents on tvOS: saves stay in Caches.
        let game = h2host_start(layer, UInt32(size.width), UInt32(size.height), bundle, caches, nil)
        if let message = discardForDiscImport(game) {
            waitingForDisc = true
            coming.isHidden = true
            label.text = message + "\n\nAfter transferring the game, return to the Home Screen and reopen Halo 2."
            return
        }
        waitingForDisc = false
        label.text = nil
        tv = game
        attachGame(tv, caches: caches)
        let link = CADisplayLink(target: self, selector: #selector(frame))
        link.preferredFramesPerSecond = 30
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    @objc private func frame() {
        guard let tv else { return }
        if h2host_status(tv) != 0 {
            link?.invalidate()
            link = nil
            detachGame()
            coming.isHidden = true
            label.text = "Halo 2 stopped.\n\n" + String(cString: h2host_message(tv))
            return
        }
        h2host_redraw(tv)
        if !coming.isHidden, h2host_has_picture(tv) { coming.isHidden = true }
        keyInput.follow()
    }

    @objc private func pause() {
        if let tv { h2host_set_paused(tv, true) }
    }

    @objc private func resume() {
        h2host_link_woke()
        if let tv { h2host_set_paused(tv, false) }
        if waitingForDisc {
            let files = FileManager.default
            let games = files.urls(for: .cachesDirectory, in: .userDomainMask)[0].appending(path: "Games")
            if files.fileExists(atPath: games.appending(path: "Incoming/ready").path)
                || files.fileExists(atPath: games.appending(path: "halo2.iso").path) {
                begin()
            }
        }
    }
}
