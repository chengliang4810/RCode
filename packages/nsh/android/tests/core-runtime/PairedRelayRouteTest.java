package com.jimuqu.gcode.nsh;

import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.function.BiConsumer;

public final class PairedRelayRouteTest {
    private static void verifyIdentity(String id, Map<String, Object> relay, BiConsumer<String, Boolean> check) throws Exception {
        Map<String, Object> direct = Map.of("type", "lan", "url", "http://127.0.0.1:1234");
        Map<String, Object> payload = Map.of("serverId", id);
        String encoded = Base64.getUrlEncoder().withoutPadding().encodeToString(
            RuntimeBridgeJson.stringify(payload).getBytes(StandardCharsets.UTF_8));
        String prefix = "gcode://connect?";
        String query = "v=2&p=" + encoded;
        for (String link : List.of(prefix + query, "\uFEFF GCODE://CONNECT/?p=" + encoded + "&v=2\n")) {
            check.accept("raw v2 query", payload.equals(PairingIdentity.decode(link)));
        }
        for (String link : List.of(prefix + query + "&v=2", prefix + query + "&p=" + encoded,
                prefix + query + "&%76=2", prefix + query + "&%70=extra", prefix + query + "&x=1",
                prefix + query + "&", prefix + query + "=", prefix + query + "#", prefix + query + "+", prefix + query + "\0",
                prefix + "%76=2&p=" + encoded, prefix + "v=%32&p=" + encoded,
                prefix + "v=2&%70=" + encoded, prefix + "v=2&p=%65" + encoded.substring(1),
                prefix + "v=2&p=", prefix + "v=2&v=2", prefix + "p=" + encoded + "&p=" + encoded,
                prefix + "v=2&p=" + "A".repeat(16_384), "gcode://connect/extra?" + query,
                "gcode://connect:80?" + query, "gcode://user@connect?" + query)) {
            try {
                PairingIdentity.decode(link);
                throw new AssertionError("ambiguous QR link accepted");
            } catch (RuntimeBridgeFailure failure) {
                check.accept("reject ambiguous raw query", "invalid_pairing".equals(failure.code));
            }
        }
        String expected = PairingIdentity.expected(payload, List.of(direct));
        check.accept("LAN only pins QR identity", id.equals(expected));
        check.accept("mixed QR pins same identity", id.equals(PairingIdentity.expected(payload, List.of(direct, relay))));
        for (Object invalid : List.of(123, "", " ", id + " ", "中", "\n" + id)) {
            try {
                PairingIdentity.expected(Map.of("serverId", invalid), List.of(direct, relay));
                throw new AssertionError("invalid QR identity accepted");
            } catch (RuntimeBridgeFailure failure) {
                check.accept("invalid QR identity", "invalid_pairing".equals(failure.code));
            }
        }
        try {
            PairingIdentity.expected(Map.of(), List.of(relay));
            throw new AssertionError("inferred identity from Relay");
        } catch (RuntimeBridgeFailure failure) {
            check.accept("no implicit Relay identity", "invalid_pairing".equals(failure.code));
        }
        try {
            PairingIdentity.expected(payload, List.of(direct, relay, Map.of("type", "relay", "serverId", "other")));
            throw new AssertionError("second Relay mismatch accepted");
        } catch (RuntimeBridgeFailure failure) {
            check.accept("every Relay pinned", "invalid_pairing".equals(failure.code));
        }
        Map<String, Object> healthy = Map.of("status", "ok", "serverId", expected);
        for (int status : List.of(403, 500, 200)) {
            for (Object body : List.of(healthy, Map.of("status", "ok"), Map.of("status", "ok", "serverId", "other"),
                    Map.of("status", "starting", "serverId", id), Map.of("serverId", id), "ok")) {
                Object wire = RuntimeBridgeJson.parse(RuntimeBridgeJson.stringify(body));
                boolean accepted = false;
                try {
                    PairingIdentity.verifyHealth(status, wire, expected);
                    accepted = true;
                } catch (RuntimeBridgeFailure failure) {
                    check.accept("health rejection classification", "host_unavailable".equals(failure.code) || "host_mismatch".equals(failure.code));
                }
                check.accept("only healthy matched Host admitted", accepted == (status == 200 && healthy.equals(body)));
            }
        }
    }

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
        verifyIdentity(relay.serverId, candidate, check);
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
