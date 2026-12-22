import CryptoKit
import Foundation
import LocalAuthentication
import NIOSSH
import Security

struct Machine: Codable, Equatable {
    var host = ""
    var user = ""
    var port = 22
    var project = ""
    var fingerprint: String?

    var valid: Bool {
        !host.isEmpty && !user.isEmpty && (1...65535).contains(port)
            && !host.contains(where: \.isWhitespace) && !user.contains(where: \.isWhitespace)
            && ![host, user, project].contains { $0.contains(where: { $0.isNewline || $0 == "\0" }) }
    }

    var command: String {
        let home = project.hasPrefix("~/") || project == "~"
        // sshd first parses the command with the login shell. Only pass it base64, even for fish and csh.
        let path = if home { project == "~" ? "/" : String(project.dropFirst()) }
                   else { project.hasPrefix("/") ? project : "./" + project }
        let directory = home ? #""$HOME$dir""# : #""$dir""#
        let script = #"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; "# +
            #"dir=$(printf %s "$1" | base64 -d) || exit 1; "# +
            "cd -- \(directory) || exit 1; exec mallee connect --koala --sessions"
        return "exec sh -c '\(script)' mallee \(Data(path.utf8).base64EncodedString())"
    }

    func verify(_ key: NIOSSHPublicKey) throws {
        let fields = String(openSSHPublicKey: key).split(separator: " ")
        guard fields.count == 2, let blob = Data(base64Encoded: String(fields[1])) else { throw ConnectionError.hostChanged }
        let digest = Data(SHA256.hash(data: blob)).base64EncodedString().trimmingCharacters(in: CharacterSet(charactersIn: "="))
        let actual = "SHA256:" + digest
        guard let fingerprint else { throw ConnectionError.verify(actual) }
        guard actual == fingerprint else { throw ConnectionError.hostChanged }
    }
}

enum ConnectionError: LocalizedError, Equatable {
    case verify(String), hostChanged, keychain(OSStatus), unauthorized, incompatible, tooLong, closed, unreadable, remote(String)

    var errorDescription: String? {
        switch self {
        case .verify: "Verify the SSH host key."
        case .hostChanged: "This machine shows another identity than before, so mallee stopped. If you reinstalled it or changed its keys, forget the connection and connect again. If not, find out why first."
        case .keychain(errSecUserCanceled): "Authentication cancelled. Unlock the SSH key to connect."
        case .keychain(errSecAuthFailed): "Set a device passcode and authenticate to use the SSH key."
        case .keychain(let status): "Can’t access the SSH key (\(status))."
        case .unauthorized: "The machine does not know this phone’s key. Paste the phone’s line in Terminal there, signed in as the same user, then connect again."
        case .incompatible: "Mallee on the machine is too old for this app. Update it there, then connect again."
        case .tooLong: "Mallee sent a line too large to read."
        case .closed: "Connection closed. Check the machine and reconnect."
        case .unreadable: "The machine sent something this app can’t read. Update the app or Mallee."
        case .remote(let message): message
        }
    }
}

enum Identity {
    @concurrent static func key() async throws -> NIOSSHPrivateKey {
        let context = LAContext()
        context.localizedReason = "Unlock Mallee’s SSH key to connect to your machine."
        return try load(service: "dev.mllee.Mallee.ssh", context: context)
    }

    static func load(service: String, context: LAContext) throws -> NIOSSHPrivateKey {
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly,
                                                            .userPresence, nil) else { throw ConnectionError.keychain(errSecParam) }
        var query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: "ed25519"
        ]
        // Upgrade in place without reading the old secret or changing the authorized public key.
        let protection: [CFString: Any] = [kSecAttrAccount: "ed25519-presence", kSecAttrAccessControl: access]
        let legacy = query.merging([kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]) { _, v in v }
        var upgraded = SecItemUpdate(legacy as CFDictionary, protection as CFDictionary)
        if upgraded == errSecDuplicateItem {
            // A downgrade generated a second key. Protect it too, and keep using the original.
            upgraded = SecItemUpdate(legacy as CFDictionary, [kSecAttrAccessControl: access] as CFDictionary)
        }
        guard upgraded == errSecSuccess || upgraded == errSecItemNotFound else { throw ConnectionError.keychain(upgraded) }
        query[kSecAttrAccount] = "ed25519-presence"
        let read = query.merging([kSecReturnData: true, kSecUseAuthenticationContext: context]) { _, v in v }
        var item: CFTypeRef?
        var status = SecItemCopyMatching(read as CFDictionary, &item)
        if status == errSecItemNotFound {
            query[kSecAttrAccessControl] = access
            query[kSecValueData] = Curve25519.Signing.PrivateKey().rawRepresentation
            let saved = SecItemAdd(query as CFDictionary, nil)
            guard saved == errSecSuccess || saved == errSecDuplicateItem else { throw ConnectionError.keychain(saved) }
            // Even the first use must pass through the Keychain access check.
            status = SecItemCopyMatching(read as CFDictionary, &item)
        }
        guard status == errSecSuccess, let data = item as? Data else { throw ConnectionError.keychain(status) }
        return try NIOSSHPrivateKey(ed25519Key: Curve25519.Signing.PrivateKey(rawRepresentation: data))
    }

    // How its line ends, so that it can be found again.
    static let comment = "mallee-iphone"

    // sshd runs this whatever is asked over the key. mallee reads only the folder from what was asked (src/serve.rs).
    // A mallee too old for that takes --phone for a folder, and its greeting is one this app calls too old.
    static let only = #"restrict,command="exec env \"PATH=$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\" mallee connect --phone" "#

    static func authorizedKey(_ key: NIOSSHPublicKey) -> String {
        only + String(openSSHPublicKey: key) + " " + comment
    }
}
