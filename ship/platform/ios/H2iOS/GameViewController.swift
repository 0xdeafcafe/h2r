import QuartzCore
import UIKit
import UniformTypeIdentifiers

/// A view whose layer is the CAMetalLayer wgpu renders into.
final class MetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }
    var metalLayer: CAMetalLayer { layer as! CAMetalLayer }
}

/// Hosts the game full screen, landscape (docs/apps/h2host/ios.md).
///
/// Input is a paired pad through GameController, or, with none, our own
/// on-screen touch controls (TouchControlsView), which feed player one
/// through h2host_touch_update. The overlay comes and goes as pads connect
/// and disconnect and as the system keyboard shows and hides; the rule
/// itself is in Rust (h2host_overlay_wanted).
final class GameViewController: GamepadViewController {
    private let metalView = MetalView()
    private var host: OpaquePointer?
    private var link: CADisplayLink?
    private var drawableSize = CGSize.zero
    private let label = UILabel()
    private let coming = HeldView()
    private let actions = UIStackView()
    private let spinner = UIActivityIndicatorView(style: .large)
    private let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    private var disc: DiscImport { DiscImport(games: documents.appending(path: "Games")) }
    private var waitingForDisc = false
    private var held: Timer?
    private var begins = false

    private let touchControls = TouchControlsView()
    private var overlayShown = false
    private var keyboardShown = false

    override var prefersStatusBarHidden: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
    // Edge swipes reach the game (and the controls) first; a second swipe
    // still opens Control Centre or goes home.
    override var preferredScreenEdgesDeferringSystemGestures: UIRectEdge { .all }
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask { .landscape }

    override func loadView() {
        view = metalView
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        h2host_link_begin(
            Bundle.main.bundlePath,
            FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].path, documents.path)
        label.textColor = .white
        label.numberOfLines = 0
        label.font = .preferredFont(forTextStyle: .body)
        label.textAlignment = .center
        let choose = UIButton(configuration: .filled())
        choose.setTitle("Choose ISO in Files", for: .normal)
        choose.addTarget(self, action: #selector(chooseDisc), for: .touchUpInside)
        let retry = UIButton(configuration: .bordered())
        retry.setTitle("Check Games folder", for: .normal)
        retry.addTarget(self, action: #selector(retryStart), for: .touchUpInside)
        actions.spacing = 12
        actions.addArrangedSubview(choose)
        actions.addArrangedSubview(retry)
        actions.isHidden = true
        coming.isHidden = true
        let status = UIStackView(arrangedSubviews: [label, coming, spinner, actions])
        status.axis = .vertical
        status.alignment = .center
        status.spacing = 20
        status.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(status)
        touchControls.frame = view.bounds
        touchControls.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        touchControls.isHidden = true
        view.addSubview(touchControls)
        onPadsChanged = { [weak self] in self?.updateOverlay() }
        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            status.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 20),
            status.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -20),
            status.centerYAnchor.constraint(equalTo: guide.centerYAnchor),
            status.heightAnchor.constraint(lessThanOrEqualTo: guide.heightAnchor),
            coming.widthAnchor.constraint(equalTo: status.widthAnchor),
        ])
        // A tap brings the keyboard back for an open field after the player
        // hid it (hiding it is not a cancel).
        let tap = UITapGestureRecognizer(target: keyInput, action: #selector(GameKeyInput.reshow))
        tap.cancelsTouchesInView = false
        // Lifting a finger off a touch control must reach it at once.
        tap.delaysTouchesEnded = false
        view.addGestureRecognizer(tap)

        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(pause), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(resume), name: UIApplication.didBecomeActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(keyboardWillShow), name: UIResponder.keyboardWillShowNotification, object: nil)
        center.addObserver(self, selector: #selector(keyboardWillHide), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        setNeedsUpdateOfScreenEdgesDeferringSystemGestures()
        setNeedsUpdateOfHomeIndicatorAutoHidden()
        updateOverlay()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let scale = view.window?.screen.nativeScale ?? UIScreen.main.nativeScale
        let size = CGSize(width: view.bounds.width * scale, height: view.bounds.height * scale)
        guard size.width > 0, size.height > 0, size != drawableSize else { return }
        let firstLayout = drawableSize == .zero
        drawableSize = size
        metalView.contentScaleFactor = scale
        metalView.metalLayer.drawableSize = size
        if let host {
            h2host_resize(host, UInt32(size.width), UInt32(size.height))
        } else if firstLayout {
            startWhenSent()
        }
    }

    /// Starts the game, once a paired computer has sent what it lacks.
    private func startWhenSent() {
        guard host == nil, held == nil else { return }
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
        guard host == nil, !begins else { return }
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
        guard host == nil else { return }
        waitingForDisc = false
        actions.isHidden = true
        controllerUserInteractionEnabled = false
        label.text = nil
        let files = FileManager.default
        let bundle = Bundle.main.bundlePath
        let caches = files.urls(for: .cachesDirectory, in: .userDomainMask)[0].path
        let layer = Unmanaged.passUnretained(metalView.metalLayer).toOpaque()
        let game = h2host_start(layer, UInt32(size.width), UInt32(size.height), bundle, caches, documents.path)
        if let message = discardForDiscImport(game) {
            showImport(message)
            return
        }
        host = game
        attachGame(host, caches: caches)
        touchControls.host = host
        let link = CADisplayLink(target: self, selector: #selector(frame))
        link.preferredFramesPerSecond = 30
        link.add(to: .main, forMode: .common)
        self.link = link
        updateOverlay()
    }

    @objc private func frame() {
        guard let host else { return }
        if h2host_status(host) != 0 {
            link?.invalidate()
            link = nil
            detachGame()
            coming.isHidden = true
            updateOverlay()
            label.text = "Halo 2 stopped.\n\n" + String(cString: h2host_message(host))
            return
        }
        h2host_redraw(host)
        if !coming.isHidden, h2host_has_picture(host) { coming.isHidden = true }
        keyInput.follow()
        if overlayShown { touchControls.tick() }
    }

    @objc private func pause() {
        link?.isPaused = true
        touchControls.releaseAll()
        if let host { h2host_set_paused(host, true) }
    }

    @objc private func resume() {
        link?.isPaused = false
        h2host_link_woke()
        if let host { h2host_set_paused(host, false) }
        if waitingForDisc, presentedViewController == nil, disc.hasDisc { retryStart() }
    }

    @objc private func keyboardWillShow() {
        keyboardShown = true
        updateOverlay()
    }

    @objc private func keyboardWillHide() {
        keyboardShown = false
        updateOverlay()
    }

    private func updateOverlay() {
        let wanted = link != nil && h2host_overlay_wanted(padCount, keyboardShown)
        if wanted != overlayShown {
            overlayShown = wanted
            if !wanted { touchControls.releaseAll() }
            touchControls.isHidden = !wanted
            if let host { h2host_touch_shown(host, wanted) }
        }
        view.bringSubviewToFront(touchControls)
    }
}

extension GameViewController: UIDocumentPickerDelegate {
    private func showImport(_ message: String) {
        waitingForDisc = true
        coming.isHidden = true
        controllerUserInteractionEnabled = true
        actions.isHidden = false
        label.text = message
    }

    @objc private func retryStart() {
        guard waitingForDisc else { return }
        begin()
    }

    @objc private func chooseDisc() {
        guard waitingForDisc, presentedViewController == nil else { return }
        // Read in place to avoid making two multi-gigabyte copies.
        let picker = UIDocumentPickerViewController(
            forOpeningContentTypes: [UTType(filenameExtension: "iso") ?? .data], asCopy: false)
        picker.delegate = self
        present(picker, animated: true)
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard waitingForDisc, host == nil, let source = urls.first else { return }
        waitingForDisc = false
        actions.isHidden = true
        label.text = "Copying \(source.lastPathComponent)… Keep Halo 2 open."
        spinner.startAnimating()
        DispatchQueue.global(qos: .userInitiated).async { [disc] in
            let result = Result { try disc.stage(source) }
            DispatchQueue.main.async {
                self.spinner.stopAnimating()
                switch result {
                case .success:
                    if UIApplication.shared.applicationState == .active {
                        self.begin()
                    } else {
                        self.showImport("ISO copied. Ready to start Halo 2.")
                    }
                case .failure(let error):
                    self.showImport("Couldn’t import the ISO. " + error.localizedDescription)
                }
            }
        }
    }
}
