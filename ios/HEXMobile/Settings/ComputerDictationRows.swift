import SwiftUI
import UIKit

/// Labs › Transcribe on my computer: its switch and, while it is on, pairing with a computer
/// (typed, or filled in from a `hex-pair://` QR code link) or the paired computer with Forget
/// and Use only my computer.
struct ComputerDictationRows: View {
    @Binding var revision: Int
    @State private var address = ""
    @State private var code = ""
    @State private var message: String?
    @State private var pairing = false

    private var settings: ComputerDictationSettings { ComputerDictationSettings() }

    var body: some View {
        let _ = revision
        SettingsToggleRow(
            title: String(localized: "Transcribe on my computer"),
            detail: String(localized: "Sends each dictation to Hex on your own computer over your tailnet or home network and types the text it sends back. On the computer, turn on Labs › Phones can dictate through this computer, then run hex phones pair."),
            isOn: Binding(
                get: { settings.isEnabled },
                set: { settings.isEnabled = $0; revision += 1 }
            )
        )
        if settings.isEnabled {
            SettingsDivider()
            if let computer = settings.computer {
                HStack {
                    SettingsRowLabel(title: String(localized: "Paired with \(computer.host)"))
                    Spacer(minLength: 8)
                    Button(String(localized: "Forget")) {
                        settings.forget()
                        revision += 1
                    }
                    .accessibilityIdentifier("computer-dictation-forget")
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                SettingsDivider()
                SettingsToggleRow(
                    title: String(localized: "Use only my computer"),
                    detail: String(localized: "No speech model loads in the keyboard. When your computer can’t answer, the dictation fails instead of being transcribed here."),
                    isOn: Binding(
                        get: { settings.onlyComputer },
                        set: { settings.onlyComputer = $0; revision += 1 }
                    )
                )
            } else {
                pairingForm
            }
        }
    }

    private var pairingForm: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField(String(localized: "Computer address"), text: $address)
                .textContentType(.URL)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityLabel(String(localized: "Computer address"))
            TextField(String(localized: "Pairing code"), text: $code)
                .textInputAutocapitalization(.characters)
                .autocorrectionDisabled()
                .accessibilityLabel(String(localized: "Pairing code"))
            if let message {
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .accessibilityIdentifier("computer-dictation-message")
            }
            Button(pairing ? String(localized: "Pairing…") : String(localized: "Pair")) {
                pair()
            }
            .disabled(pairing || address.isEmpty || code.isEmpty)
            .accessibilityIdentifier("computer-dictation-pair")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .onAppear {
            if let offer = settings.offer {
                address = offer.url
                code = offer.code
                settings.offer = nil
            }
        }
    }

    private func pair() {
        switch ComputerAddress.problem(address) {
        case .notAnAddress:
            message = String(localized: "Enter the address hex phones pair shows, such as http://100.101.1.2:47831.")
            return
        case .unencrypted:
            message = String(localized: "Use an https address, or a tailnet or home network address written as numbers.")
            return
        case nil:
            break
        }
        pairing = true
        message = nil
        let offer = PairingOffer(url: address.trimmingCharacters(in: .whitespaces), code: code.trimmingCharacters(in: .whitespaces))
        let name = UIDevice.current.name
        Task {
            let result = await ComputerClient().pair(offer, name: name)
            pairing = false
            switch result {
            case .paired(let computer):
                settings.save(computer)
                revision += 1
            case .wrongCode:
                message = String(localized: "That code is wrong. Check it and try again.")
            case .noCode:
                message = String(localized: "That code expired or was already used. Run hex phones pair again.")
            case .unreachable:
                message = String(localized: "Couldn’t reach that computer. Is Hex running there, with this iPhone on the same tailnet or network?")
            }
        }
    }
}
