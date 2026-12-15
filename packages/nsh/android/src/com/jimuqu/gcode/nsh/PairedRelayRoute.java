package com.jimuqu.gcode.nsh;

import java.util.List;
import java.util.Map;

final class PairedRelayRoute {
    static final String PATH = "/api/client-auth/connection/candidates";

    private PairedRelayRoute() {}

    static String approvedClient(ConnectionEditorRelay relay, String pairingID, Map<String, Object> body) {
        if (relay == null || pairingID == null || body == null) return null;
        Map<String, Object> client = RuntimeBridgeJson.object(body.get("client"));
        if (client == null || !Boolean.TRUE.equals(client.get("usesRelay"))
                || !pairingID.equals(client.get("pairingId"))) return null;
        String id = RuntimeBridgeJson.string(client.get("id"));
        return id != null && relay.validBackup(id, pairingID) ? id : null;
    }

    static boolean matches(ConnectionEditorConnection original, Map<String, Object> body) {
        ConnectionEditorRelay pinned = original.failoverRelay;
        if (pinned == null || body == null || !pinned.serverId.equals(body.get("serverId"))
                || original.clientID == null || !original.clientID.equals(approvedClient(pinned, original.pairingID, body))) return false;
        List<Object> candidates = RuntimeBridgeJson.array(body.get("candidates"));
        if (candidates == null) return false;
        boolean found = false;
        for (Object item : candidates) {
            Map<String, Object> candidate = RuntimeBridgeJson.object(item);
            if (candidate == null || !"relay".equals(candidate.get("type"))) continue;
            if (found || !pinned.serverId.equals(candidate.get("serverId"))
                    || !pinned.hostEncPubJwk.equals(candidate.get("hostEncPubJwk"))
                    || !(candidate.get("relayUrl") instanceof String)) return false;
            try {
                if (!pinned.relayUrl.equals(ConnectionEditorRelay.canonicalAddress((String) candidate.get("relayUrl")))) return false;
            } catch (ConnectionEditorFailure invalid) {
                return false;
            }
            found = true;
        }
        return found;
    }
}
