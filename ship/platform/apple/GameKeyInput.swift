import GameController
import UIKit

/// Both device apps use the same GameController backend in Rust. Keep
/// UIKit from moving focus or activating a control on the same button.
class GamepadViewController: GCEventViewController {
    let keyInput = GameKeyInput()
    private(set) var padCount: UInt32 = 0
    private var preview: ScreenPreview?

    func attachGame(_ host: OpaquePointer?, caches: String) {
        guard h2host_status(host) == 0 else { return }
        keyInput.host = host
        preview = ScreenPreview(caches: caches) { name, yaml in
            _ = h2host_reload_screen(name, yaml)
        }
    }

    func detachGame() {
        preview = nil
        keyInput.host = nil
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        controllerUserInteractionEnabled = false
        view.addSubview(keyInput)
        #if os(tvOS)
        // Only UIKit's keyboard needs remote navigation through the UI.
        keyInput.onKeyboardChange = { [weak self] shown in
            self?.controllerUserInteractionEnabled = shown
        }
        #endif
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect,
                     UIApplication.didBecomeActiveNotification] {
            center.addObserver(self, selector: #selector(refreshPads), name: name, object: nil)
        }
        refreshPads()
    }

    @objc private func refreshPads() {
        let pads = GCController.controllers().filter {
            h2host_pad_counts(false, $0.extendedGamepad != nil)
        }
        for controller in pads {
            guard let pad = controller.extendedGamepad else { continue }
            // Start and Back can both be held in the game. Ask for their
            // events directly so long presses aren't eaten by shortcuts.
            pad.buttonMenu.preferredSystemGestureState = .disabled
            pad.buttonOptions?.preferredSystemGestureState = .disabled
        }
        let count = UInt32(pads.count)
        guard count != padCount else { return }
        padCount = count
        keyInput.useGameKeyboard = count > 0
        onPadsChanged?()
    }

    var onPadsChanged: (() -> Void)?

    /// Return a retry prompt only for an external-disc build with a
    /// complete game framework. Never offer to import over a live shell.
    func discardForDiscImport(_ game: OpaquePointer?) -> String? {
        let files = FileManager.default
        let bundle = Bundle.main.bundlePath
        let module = bundle + "/Frameworks/h2game.framework/h2game"
        guard h2host_status(game) == 2,
              !files.fileExists(atPath: bundle + "/disc/default.xbe"),
              files.fileExists(atPath: module), files.fileExists(atPath: module + ".stamp")
        else { return nil }
        let message = String(cString: h2host_message(game))
        return h2host_discard_failed_start(game) ? message : nil
    }
}

/// An invisible first responder that brings up the system keyboard while the
/// game's virtual keyboard has a field open, and hands what is typed to the
/// game (docs/platform/input/host-keyboard.md). Shared by the tvOS and iOS apps.
///
/// Plain `UIKeyInput`, not `UITextInput`: the system then never shows marked
/// (composing) text here, and only committed text arrives, as on the Mac.
/// Return arrives as "\n", which the Rust side turns into Done. Hiding the
/// keyboard does not cancel the field; Escape on a hardware keyboard does,
/// like the game's own Back.
final class GameKeyInput: UIView, UIKeyInput {
    var host: OpaquePointer?
    var onKeyboardChange: ((Bool) -> Void)?

    /// Leave the game's keyboard visible for a paired controller, even
    /// when the player switches devices in the middle of entering a name.
    var useGameKeyboard = false {
        didSet {
            guard fieldOpen, oldValue != useGameKeyboard else { return }
            if useGameKeyboard { resignFirstResponder() } else { reshow() }
        }
    }

    override var canBecomeFirstResponder: Bool { true }

    // Always true, so deleteBackward is sent even though this view keeps no
    // text: the game's field holds it.
    var hasText: Bool { true }

    func insertText(_ text: String) {
        guard let host else { return }
        _ = h2host_text_insert(host, text)
    }

    func deleteBackward() {
        guard let host else { return }
        _ = h2host_text_delete_backward(host)
    }

    // Names, gamertags and clan names: no corrections or smart punctuation.
    var autocorrectionType: UITextAutocorrectionType = .no
    var autocapitalizationType: UITextAutocapitalizationType = .none
    var spellCheckingType: UITextSpellCheckingType = .no
    var smartQuotesType: UITextSmartQuotesType = .no
    var smartDashesType: UITextSmartDashesType = .no
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    // Not asciiCapable: the game has accent pages and filters what it can't draw.
    var keyboardType: UIKeyboardType = .default
    var returnKeyType: UIReturnKeyType = .done
    var keyboardAppearance: UIKeyboardAppearance = .dark

    override var keyCommands: [UIKeyCommand]? {
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancelField))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape]
    }

    @objc private func cancelField() {
        guard let host else { return }
        _ = h2host_text_cancel(host)
    }

    /// Track the active field even when a pad handles all text entry.
    /// Call once per display frame.
    func follow() {
        guard let host else { return }
        switch h2host_text_edge(host) {
        case 1:
            fieldOpen = true
            if !useGameKeyboard { reshow() }
        case -1:
            fieldOpen = false
            resignFirstResponder()
        default:
            break
        }
    }

    /// A field is open (the keyboard may have been dismissed meanwhile).
    private(set) var fieldOpen = false

    @discardableResult
    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { onKeyboardChange?(false) }
        return resigned
    }

    /// Brings the keyboard back for an open field after the player hid it.
    @objc func reshow() {
        if fieldOpen && !isFirstResponder {
            onKeyboardChange?(true)
            if !becomeFirstResponder() { onKeyboardChange?(false) }
        }
    }
}
