import Foundation

@main struct ConnectionTransportHarness {
    static func require(_ value: @autoclosure () -> Bool, _ message: String) {
        if !value() { fatalError(message) }
    }
    static func rejects(_ work: () throws -> Void) {
        do { try work(); fatalError("Expected rejection") } catch { }
    }
    @MainActor static func checkFailover() throws {
        let host = URL(string: "http://192.0.2.3:4040")!
        let relay = RelayConfiguration(relayUrl: "wss://relay.example.invalid/ws", serverId: "server-a", hostEncPubJwk: ["x": "synthetic-a"])
        let client: [String: Any] = ["id": "phone-a", "pairingId": "pair-a", "usesRelay": true]
        let candidate: [String: Any] = ["type": "relay", "relayUrl": relay.relayUrl, "serverId": relay.serverId, "hostEncPubJwk": relay.hostEncPubJwk]
        let metadata: [String: Any] = ["serverId": relay.serverId, "client": client, "candidates": [["type": "lan", "url": "http://unrelated.example.invalid"], candidate]]
        let value = try JSONSerialization.jsonObject(with: JSONSerialization.data(withJSONObject: metadata)) as! [String: Any]
        let fallback = PairedRelay(candidates: [relay], pairingID: "pair-a", receipt: value)!
        require(PairedRelay(candidates: [relay, relay], pairingID: "pair-a", receipt: value) == nil, "Accepted ambiguous QR")
        require(PairedRelay(candidates: [relay], pairingID: "pair-b", receipt: value) == nil, "Accepted another pairing")
        let store = try ConnectionStore()
        try store.save(url: host, token: "synthetic-paired", label: "Paired", failover: fallback)
        let cold = try ConnectionStore(memoryData: store.persisted)
        let original = cold.selected!
        require(original.failover == fallback && original.relay == nil, "Cold restore must start direct")
        require(original.publicValue["failover"] == nil && original.editorValue["clientID"] == nil, "Exposed pairing metadata")
        var wrong = value
        let invalidClients: [(String, Any)] = [("id", "phone-b"), ("pairingId", "pair-b"), ("usesRelay", false), ("usesRelay", 1)]
        for (key, replacement) in invalidClients {
            var invalid = client
            invalid[key] = replacement
            wrong["client"] = invalid
            let decoded = try JSONSerialization.jsonObject(with: JSONSerialization.data(withJSONObject: wrong)) as! [String: Any]
            require(!cold.activateRelay(for: original, response: decoded), "Accepted wrong authorization")
        }
        wrong = value
        wrong["serverId"] = "server-b"
        require(!cold.activateRelay(for: original, response: wrong), "Accepted another host")
        wrong = value
        wrong["candidates"] = [candidate, candidate]
        require(!cold.activateRelay(for: original, response: wrong), "Accepted ambiguous discovery")
        let invalidCandidates: [(String, Any)] = [("serverId", "server-b"), ("relayUrl", "wss://other.example.invalid/ws"), ("hostEncPubJwk", ["x": "other"])]
        for (key, replacement) in invalidCandidates {
            var invalid = candidate
            invalid[key] = replacement
            wrong["candidates"] = [invalid]
            require(!cold.activateRelay(for: original, response: wrong), "Accepted substituted relay")
        }
        require(cold.activateRelay(for: original, response: value), "Failed authorized switch")
        require(!cold.activateRelay(for: original, response: value), "Repeated switch")
        let current = cold.selected!
        let attachment = try cold.attachmentConnection(connectionID: original.id, transportID: original.transportID!, authorizationID: original.authorizationID!, version: original.editorVersion!)
        require(current.relay == relay && attachment.relay == relay && current.url == host, "Unexpected routing")
        require(current.authorizationID == original.authorizationID && current.transportID == original.transportID, "Changed host identity")
        require(cold.persisted == store.persisted, "Transient switch rewrote storage")
        try cold.unselect()
        require(!cold.activateRelay(for: original, response: value), "Disconnected selection accepted")
        try cold.select(original.id)
        require(cold.selected?.relay == nil, "Switched a different selection")
        try cold.save(url: host, token: "synthetic-new", label: "New")
        require(cold.selected?.failover == nil && !cold.activateRelay(for: original, response: value), "Reused old authorization")
        require(PairedRelay.isTransportLoss(.cannotConnectToHost) && PairedRelay.isTransportLoss(.timedOut), "Cold start unavailable")
        require(!PairedRelay.isTransportLoss(.cancelled) && !PairedRelay.isTransportLoss(.serverCertificateUntrusted), "Switched on trust failure or cancellation")
        let unauthorized = Data(#"{"code":"unauthorized"}"#.utf8)
        require(PairedRelay.revoked(status: 401, contentType: "application/json; charset=utf-8", body: unauthorized), "Missed revocation")
        require(PairedRelay.revoked(status: 401, contentType: nil, body: unauthorized), "Dropped revocation without MIME")
        require(!PairedRelay.revoked(status: 403, contentType: "application/json", body: unauthorized), "Forbidden treated as revocation")
        require(!PairedRelay.revoked(status: 401, contentType: "text/html", body: unauthorized), "Wrong MIME treated as revocation")
        require(!PairedRelay.revoked(status: 401, contentType: "application/json", body: Data("{}".utf8)), "Missing revocation code")
    }
    @MainActor static func main() throws {
        try checkFailover()
        let direct = URL(string: "https://host.example.invalid")!
        let store = try ConnectionStore()
        try store.save(url: direct, token: "synthetic-token", label: "Kept")
        let original = store.selected!
        let first = original.transportID!
        require(UUID(uuidString: first) != nil, "Identity is not opaque UUID")
        require(original.authorizationID != nil && original.editorVersion != nil, "Missing durable identity")
        let cold = try ConnectionStore(memoryData: store.persisted)
        require(cold.selected?.transportID == first, "Cold restore changed partition")
        require(Set(original.publicValue.keys) == Set(["id", "label", "url", "transport", "lastUsedAt", "transportID", "authorizationID"]), "Snapshot leaked private partition mapping")
        let beforeFailure = store.persisted
        store.failWrites = true
        rejects { try store.save(url: URL(string: "https://other.example.invalid")!, token: "synthetic-new-token", label: "Rejected") }
        require(store.persisted == beforeFailure && store.selected?.transportID == first && store.selected?.id == original.id, "Failed atomic write published connection or temporary UUID")
        store.failWrites = false
        try store.save(url: URL(string: "https://HOST.example.invalid:443/")!, token: "synthetic-rotated-token", label: "New label")
        require(store.selected?.transportID == first && store.selected?.id == original.id, "Equivalent origin or credential rotation changed partition")
        require(store.selected?.authorizationID != original.authorizationID, "Reauthorization reused prior authorization")
        let version = store.selected!.editorVersion!
        try store.edit(ConnectionEditorInput(["id": original.id, "version": version, "label": "Rename"]))
        require(store.selected?.transportID == first, "Rename changed partition")
        try store.remove(original.id)
        try store.save(url: direct, token: "synthetic-third-token", label: "Recreated")
        require(store.selected?.id != original.id && store.selected?.transportID == first, "New record ID for same transport lost partition")
        let record = store.selected!
        try store.replace(id: record.id, version: record.editorVersion!, url: URL(string: "https://host.example.invalid:444")!, token: "synthetic-fourth-token", label: "Different port", relay: nil)
        require(store.selected?.id == record.id && store.selected?.transportID != first, "Port change reused partition")
        let changed = store.selected!
        try store.replace(id: changed.id, version: changed.editorVersion!, url: direct, token: "synthetic-fifth-token", label: "Return", relay: nil)
        require(store.selected?.transportID == first, "Returning to same transport lost stable mapping")
        let relayA = RelayConfiguration(relayUrl: "wss://relay.example.invalid/device/path", serverId: "device-a", hostEncPubJwk: ["x": "synthetic-key"])
        let relayEquivalent = RelayConfiguration(relayUrl: "wss://RELAY.example.invalid:443/device/path", serverId: "device-a", hostEncPubJwk: ["x": "synthetic-rotated-key"])
        let relayB = RelayConfiguration(relayUrl: "wss://second.example.invalid/device/path", serverId: "device-a", hostEncPubJwk: [:])
        let relayPath = RelayConfiguration(relayUrl: "wss://relay.example.invalid/other/path", serverId: "device-a", hostEncPubJwk: [:])
        let relayDevice = RelayConfiguration(relayUrl: relayA.relayUrl, serverId: "device-b", hostEncPubJwk: [:])
        let placeholder = URL(string: "https://relay.invalid")!
        var relayIDs: [String] = []
        for relay in [relayA, relayB, relayPath, relayDevice] {
            try store.save(url: placeholder, token: "synthetic-relay-token", label: "Relay", relay: relay)
            relayIDs.append(store.selected!.transportID!)
        }
        require(Set(relayIDs + [first]).count == 5, "Relay origin/path/device or direct partition merged")
        try store.save(url: placeholder, token: "synthetic-other-token", label: "Same route", relay: relayEquivalent)
        require(store.selected?.transportID == relayIDs[0], "Relay credential/key rotation or equivalent origin changed partition")
        let relayRecord = store.selected!
        rejects { try store.replace(id: relayRecord.id, version: relayRecord.editorVersion!, url: direct, token: "synthetic-authorized-token", label: "Direct", relay: nil) }
        try store.remove(record.id)
        try store.replace(id: relayRecord.id, version: relayRecord.editorVersion!, url: direct, token: "synthetic-authorized-token", label: "Direct", relay: nil)
        require(store.selected?.id == relayRecord.id && store.selected?.transportID == first && store.selected?.relay == nil, "Authorized Relay/direct replacement used record identity")
        let restored = try ConnectionStore(memoryData: store.persisted)
        require(restored.selected?.transportID == first, "Durable mapping lost after route replacement")
        let bytes = store.persisted!
        let data = try JSONSerialization.jsonObject(with: bytes) as! [String: Any]
        let partitions = data["transportPartitions"] as! [[String: Any]]
        let mappingText = String(data: try JSONSerialization.data(withJSONObject: partitions), encoding: .utf8)!
        require(!mappingText.contains("synthetic-") && !mappingText.contains("hostEncPubJwk") && !mappingText.contains("token"), "Transport mapping persisted credentials")
        for mode in ["null", "duplicate-tuple", "duplicate-id", "malformed-id", "credential-route", "missing-map", "wrong-connection-id", "extra-field"] {
            var malformed = data
            var items = partitions
            switch mode {
            case "null": malformed["transportPartitions"] = NSNull()
            case "duplicate-tuple": items.append(items[0]); malformed["transportPartitions"] = items
            case "duplicate-id": items[1]["id"] = items[0]["id"]; malformed["transportPartitions"] = items
            case "malformed-id": items[0]["id"] = "not-an-opaque-uuid"; malformed["transportPartitions"] = items
            case "credential-route": items[0]["transport"] = ["address": "https://user:synthetic@host.example.invalid"]; malformed["transportPartitions"] = items
            case "missing-map": malformed.removeValue(forKey: "transportPartitions")
            case "wrong-connection-id":
                var rows = malformed["connections"] as! [[String: Any]]; rows[0]["transportID"] = UUID().uuidString.lowercased(); malformed["connections"] = rows
            default: items[0]["credential"] = "synthetic"; malformed["transportPartitions"] = items
            }
            let broken = try JSONSerialization.data(withJSONObject: malformed)
            rejects { _ = try ConnectionStore(memoryData: broken) }
        }
        var full = data, fullPartitions = partitions
        while fullPartitions.count < ConnectionEditorRecords.transportPartitionLimit {
            fullPartitions.append(["transport": ["address": "https://capacity-\(fullPartitions.count).example.invalid"], "id": UUID().uuidString.lowercased()])
        }
        full["transportPartitions"] = fullPartitions
        let capacityBytes = try JSONSerialization.data(withJSONObject: full)
        let capacity = try ConnectionStore(memoryData: capacityBytes)
        rejects { try capacity.save(url: URL(string: "https://overflow.example.invalid")!, token: "synthetic", label: "Overflow") }
        require(capacity.persisted == capacityBytes && capacity.selected?.transportID == first, "Capacity failure evicted stable partition or changed connection")
        print("connection-transport atomic harness passed")
    }
}
