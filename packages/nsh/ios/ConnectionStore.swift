import Foundation
import Security

struct RelayConfiguration: Codable, Hashable {
    let relayUrl: String
    let serverId: String
    let hostEncPubJwk: [String: String]
    static func canonicalAddress(_ value: String) throws -> String {
        guard var components = URLComponents(string: value),
              ["ws", "wss"].contains(components.scheme?.lowercased() ?? ""),
              let host = components.host, !host.isEmpty,
              components.user == nil, components.password == nil,
              components.query == nil, components.fragment == nil,
              components.port == nil || (1...65535).contains(components.port!),
              !value.contains("\\"), !value.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { throw ConnectionEditorFailure.invalid }
        components.scheme = components.scheme?.lowercased(); components.host = host.lowercased()
        if (components.scheme == "wss" && components.port == 443) || (components.scheme == "ws" && components.port == 80) { components.port = nil }
        guard let address = components.string, components.url != nil else { throw ConnectionEditorFailure.invalid }
        return address
    }
}

struct PairedRelay: Codable, Equatable {
    static func revoked(status: Int, contentType: String?, body: Data) -> Bool {
        let mime = contentType?.split(separator: ";").first?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard status == 401, body.count <= 512, mime == nil || mime == "application/json",
              let value = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any] else { return false }
        return value["code"] as? String == "unauthorized"
    }

    static func isTransportLoss(_ code: URLError.Code) -> Bool {
        [.cannotConnectToHost, .cannotFindHost, .dnsLookupFailed, .networkConnectionLost, .notConnectedToInternet, .timedOut].contains(code)
    }

    let relay: RelayConfiguration
    let clientID: String
    let pairingID: String

    init?(candidates: [RelayConfiguration], pairingID: String, receipt: [String: Any]) {
        guard candidates.count == 1, let relay = candidates.first,
              !relay.serverId.isEmpty, !relay.hostEncPubJwk.isEmpty,
              !pairingID.isEmpty, pairingID.utf8.count <= 256,
              let client = receipt["client"] as? [String: Any],
              let id = client["id"] as? String, !id.isEmpty, id.utf8.count <= 256,
              client["pairingId"] as? String == pairingID,
              let allowed = client["usesRelay"] as? NSNumber,
              String(cString: allowed.objCType) == "c", allowed.boolValue else { return nil }
        self.relay = relay
        self.pairingID = pairingID
        clientID = id
    }

    func matches(_ response: [String: Any]) -> Bool {
        guard response["serverId"] as? String == relay.serverId,
              let candidates = response["candidates"] as? [[String: Any]] else { return false }
        let relays = candidates.filter { $0["type"] as? String == "relay" }
        guard relays.count == 1, let value = relays.first,
              let address = value["relayUrl"] as? String,
              (try? RelayConfiguration.canonicalAddress(address)) == relay.relayUrl,
              value["serverId"] as? String == relay.serverId,
              value["hostEncPubJwk"] as? [String: String] == relay.hostEncPubJwk else { return false }
        return PairedRelay(candidates: [relay], pairingID: pairingID, receipt: response) == self
    }
}

struct SavedConnection: Codable {
    let id: String
    var label: String
    let url: URL
    let token: String
    var lastUsedAt: Double
    var relay: RelayConfiguration? = nil
    var editorVersion: String? = nil
    var authorizationID: String? = nil
    var transportID: String? = nil
    var failover: PairedRelay? = nil
    var publicValue: [String: Any] {
        var value: [String: Any] = ["id": id, "label": label, "url": relay?.relayUrl ?? url.absoluteString, "transport": relay == nil ? "direct" : "relay", "lastUsedAt": lastUsedAt]
        if let authorizationID { value["authorizationID"] = authorizationID }
        if let transportID { value["transportID"] = transportID }
        return value
    }
    var editorValue: [String: Any] {
        var value = publicValue
        value["version"] = editorVersion
        return value
    }
}

enum NativeFailure: LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let value) = self { return value }; return nil }
}

/// One atomic Keychain record contains metadata and credentials. No UserDefaults credential copy.
@MainActor final class ConnectionStore {
    private typealias State = ConnectionEditorRecords
    private let service = "com.jimuqu.gcode.nsh.connections"
    private var state: State
    private var relayAuthorization: String?
    init() throws {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: "connections", kSecReturnData as String: true]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { state = State() }
        else if status == errSecSuccess, let bytes = result as? Data { state = try JSONDecoder().decode(State.self, from: bytes) }
        else { throw NativeFailure.message("无法读取设备安全存储 (\(status))") }
    }
    var selected: SavedConnection? {
        state.connections.first { $0.id == state.selected }.map(routed)
    }
    private func routed(_ connection: SavedConnection) -> SavedConnection {
        var value = connection
        if let relayAuthorization, value.id == state.selected, value.authorizationID == relayAuthorization,
           value.relay == nil, let fallback = value.failover {
            value.relay = fallback.relay
        }
        return value
    }
    func activateRelay(for original: SavedConnection, response: [String: Any]) -> Bool {
        guard let current = selected, current.id == original.id, current.relay == nil,
              current.url == original.url, current.token == original.token,
              let authorization = current.authorizationID, authorization == original.authorizationID,
              current.editorVersion == original.editorVersion, current.transportID == original.transportID,
              let failover = current.failover, failover == original.failover,
              failover.matches(response) else { return false }
        relayAuthorization = authorization
        return true
    }
    /// Reconstitute only the exact original attachment authorization. Selection
    /// and metadata edits do not grant a replacement credential this authority.
    func attachmentConnection(connectionID: String, transportID: String, authorizationID: String, version: String) throws -> SavedConnection {
        guard let connection = state.connections.first(where: { $0.id == connectionID && $0.transportID == transportID && $0.authorizationID == authorizationID && $0.editorVersion == version }) else { throw NativeFailure.message("attachment_original_authorization_unavailable") }
        return routed(connection)
    }
    var snapshot: [String: Any] {
        ["connections": state.connections.sorted { $0.lastUsedAt > $1.lastUsedAt }.map(\.publicValue), "selected": state.selected as Any? ?? NSNull()]
    }
    private func commit(_ next: State, acknowledging: AuthorizationRetirement? = nil) throws {
        let previous = state.selected
        try state.commit(next, acknowledging: acknowledging, persist: persist)
        if previous != state.selected || selected?.authorizationID != relayAuthorization { relayAuthorization = nil }
    }
    private func persist(_ data: Data) throws {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: "connections"]
        var status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var item = query
            item[kSecValueData as String] = data
            item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw NativeFailure.message("无法保存设备连接 (\(status))") }
    }
    func save(url: URL, token: String, label: String, relay: RelayConfiguration? = nil, failover: PairedRelay? = nil) throws {
        var next = state
        let transport = try ConnectionTransport(url: url, relay: relay)
        let existing = try next.connections.first { try ConnectionTransport(url: $0.url, relay: $0.relay) == transport }
        let value = SavedConnection(id: existing?.id ?? UUID().uuidString, label: label.isEmpty ? (relay?.serverId ?? url.host ?? "GCode") : label, url: url, token: token, lastUsedAt: Date().timeIntervalSince1970 * 1000, relay: relay, editorVersion: UUID().uuidString, authorizationID: UUID().uuidString.lowercased(), failover: failover)
        next.connections.removeAll { $0.id == value.id }
        next.connections.append(value); next.selected = value.id
        try commit(next)
    }
    func editor(_ id: String, version: String? = nil) throws -> [String: Any] {
        try state.connection(id, version: version).editorValue
    }
    func edit(_ input: ConnectionEditorInput) throws {
        let next = try state.editing(input)
        if try state.connection(input.id).editorVersion == next.connection(input.id).editorVersion { return }
        do { try commit(next) } catch { throw ConnectionEditorFailure.storage }
    }
    func validateReplacement(id: String, version: String, input: [String: Any]) throws {
        try state.validateReplacement(id: id, version: version, input: input)
    }
    func replace(id: String, version: String, url: URL, token: String, label: String, relay: RelayConfiguration?, failover: PairedRelay? = nil) throws {
        let candidate = SavedConnection(id: id, label: label.isEmpty ? (relay?.serverId ?? url.host ?? "GCode") : label, url: url, token: token, lastUsedAt: 0, relay: relay, failover: failover)
        let next = try state.replacing(id: id, version: version, candidate: candidate)
        do { try commit(next) }
        catch let failure as AuthorizationRetirementFailure { throw failure }
        catch { throw ConnectionEditorFailure.storage }
    }
    func select(_ id: String) throws {
        guard let index = state.connections.firstIndex(where: { $0.id == id }) else { throw NativeFailure.message("连接已不存在") }
        var next = state
        next.selected = id; next.connections[index].lastUsedAt = Date().timeIntervalSince1970 * 1000
        try commit(next)
    }
    func unselect() throws {
        guard state.selected != nil else { return }
        var next = state
        next.selected = nil
        try commit(next)
    }
    func remove(_ id: String) throws {
        var next = state
        next.connections.removeAll { $0.id == id }
        if next.selected == id { next.selected = nil }
        try commit(next)
    }
    /// Native cleanup only; never expose these identities as JS mutation authority.
    var pendingAuthorizationRetirements: [AuthorizationRetirement] { state.pendingAuthorizationRetirements }
    /// Call only after NotificationBridge successfully retires this exact pair.
    /// A failed ACK write preserves pending; retry cleanup, never the original mutation.
    func acknowledgeAuthorizationRetirement(connectionID: String, authorizationID: String) throws {
        let retired = try AuthorizationRetirement(connectionID: connectionID, authorizationID: authorizationID)
        guard state.pendingAuthorizationRetirements.contains(retired) else { return }
        try commit(state, acknowledging: retired)
    }
}
