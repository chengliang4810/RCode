package com.jimuqu.gcode.nsh;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.function.BiConsumer;

public final class PairedRelayRouteTest {
    public static void verify(ConnectionEditorRelay relay, ConnectionEditorRelay other,
                              BiConsumer<String, Boolean> check) throws Exception {
        String id = UUID.randomUUID().toString();
        String pairing = "pair_" + UUID.randomUUID();
        ConnectionEditorConnection original = new ConnectionEditorConnection("one", "Desktop", "http://localhost:1234",
            UUID.randomUUID().toString(), 10, null, "v1", "auth1", "transport1");
        Map<String, Object> client = new LinkedHashMap<>(Map.of("id", id, "pairingId", pairing, "usesRelay", true));
        Map<String, Object> candidate = relay.encode();
        candidate.put("type", "relay");
        candidate.put("priority", 30);
        Map<String, Object> body = new LinkedHashMap<>(Map.of(
            "serverId", relay.serverId, "client", client, "candidates", List.of(candidate)));
        String approved = PairedRelayRoute.approvedClient(relay, pairing, body);
        check.accept("redeemed client", id.equals(approved));
        check.accept("direct cannot learn relay from network", !PairedRelayRoute.matches(original, body));
        ConnectionEditorConnection direct = original.withBackup(relay, approved, pairing);
        Map<String, Object> decoded = RuntimeBridgeJson.object(RuntimeBridgeJson.parse(RuntimeBridgeJson.stringify(body)));
        check.accept("pinned candidate survives wire encoding", PairedRelayRoute.matches(direct, decoded));
        for (String field : List.of("id", "pairingId", "usesRelay")) {
            Object old = client.put(field, field.equals("usesRelay") ? false
                : (field.equals("pairingId") ? "pair_" : "") + UUID.randomUUID());
            check.accept("reject mismatched " + field, !PairedRelayRoute.matches(direct, body));
            if (!field.equals("id")) check.accept("unapproved receipt " + field,
                PairedRelayRoute.approvedClient(relay, pairing, body) == null);
            client.put(field, old);
        }
        for (String field : List.of("relayUrl", "hostEncPubJwk", "serverId", "type")) {
            Object old = candidate.put(field, field.equals("hostEncPubJwk") ? other.hostEncPubJwk : "wss://other.example/ws");
            check.accept("reject changed candidate " + field, !PairedRelayRoute.matches(direct, body));
            candidate.put(field, old);
        }
        body.put("serverId", "another-server");
        check.accept("reject mismatched host", !PairedRelayRoute.matches(direct, body));
        body.put("serverId", relay.serverId);
        body.put("candidates", List.of(candidate, candidate));
        check.accept("reject duplicate relay", !PairedRelayRoute.matches(direct, body));
        body.put("candidates", List.of());
        check.accept("reject missing relay", !PairedRelayRoute.matches(direct, body));
        body.put("candidates", List.of(Map.of("type", "lan", "url", original.url), candidate));
        check.accept("accept mixed candidates", PairedRelayRoute.matches(direct, body));
    }
}
