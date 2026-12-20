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

    func command(new: Bool, effort: Effort) -> String {
        let home = project.hasPrefix("~/") || project == "~"
        // sshd first parses the command with the login shell. Only pass it base64, even for fish and csh.
        let path = if home { project == "~" ? "/" : String(project.dropFirst()) }
                   else { project.hasPrefix("/") ? project : "./" + project }
        let directory = home ? #""$HOME$dir""# : #""$dir""#
        let script = #"export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; "# +
            #"dir=$(printf %s "$1" | base64 -d) || exit 1; "# +
            "cd -- \(directory) || exit 1; exec mallee connect --koala --agent claude --model opus --effort \(effort.rawValue)" +
            (new ? " --new" : "")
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

enum Effort: String, CaseIterable, Codable {
    case low, medium, high, xhigh, max
}

enum ConnectionError: LocalizedError, Equatable {
    case verify(String), hostChanged, keychain(OSStatus), unauthorized, incompatible, tooLong, closed, remote(String)

    var errorDescription: String? {
        switch self {
        case .verify: "Verify the SSH host key."
        case .hostChanged: "SSH host key changed. Check the machine before forgetting the saved connection."
        case .keychain(errSecUserCanceled): "Authentication cancelled. Unlock the SSH key to connect."
        case .keychain(errSecAuthFailed): "Set a device passcode and authenticate to use the SSH key."
        case .keychain(let status): "Can’t access the SSH key (\(status))."
        case .unauthorized: "SSH refused this key. Copy the public key from the menu and add it to ~/.ssh/authorized_keys on the machine."
        case .incompatible: "Update Mallee on the machine to a version with connect --koala."
        case .tooLong: "Mallee sent a line too large to read."
        case .closed: "Connection closed. Check the machine and reconnect."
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

    static func authorizedKey(_ key: NIOSSHPublicKey) -> String {
        "restrict " + String(openSSHPublicKey: key) + " mallee-iphone"
    }
}
