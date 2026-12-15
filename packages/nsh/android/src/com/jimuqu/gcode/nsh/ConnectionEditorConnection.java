package com.jimuqu.gcode.nsh;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * One saved Host. Credentials stay in this native record; {@link #publicValue()} is the
 * only shape JS receives and never contains the token or the pinned Relay key.
 */
public final class ConnectionEditorConnection {
    public final String id;
    public String label;
    public final String url;
    public final String token;
    public double lastUsedAt;
    public final ConnectionEditorRelay relay;
    public final ConnectionEditorRelay failoverRelay;
    public final String clientID;
    public final String pairingID;
    public final String hostId;
    public String editorVersion;
    public String authorizationID;
    public String transportID;

    public ConnectionEditorConnection(String id, String label, String url, String token, double lastUsedAt,
                                      ConnectionEditorRelay relay, String editorVersion, String authorizationID,
                                      String transportID) {
        this(id, label, url, token, lastUsedAt, relay, editorVersion, authorizationID, transportID, null, null, null, null);
    }

    private ConnectionEditorConnection(String id, String label, String url, String token, double lastUsedAt,
                                       ConnectionEditorRelay relay, String editorVersion, String authorizationID,
                                       String transportID, ConnectionEditorRelay failoverRelay, String clientID, String pairingID,
                                       String hostId) {
        this.id = id;
        this.label = label;
        this.url = url;
        this.token = token;
        this.lastUsedAt = lastUsedAt;
        this.relay = relay;
        this.failoverRelay = failoverRelay;
        this.clientID = clientID;
        this.pairingID = pairingID;
        this.hostId = hostId;
        this.editorVersion = editorVersion;
        this.authorizationID = authorizationID;
        this.transportID = transportID;
    }

    public ConnectionEditorConnection copy() {
        return new ConnectionEditorConnection(id, label, url, token, lastUsedAt, relay, editorVersion, authorizationID,
            transportID, failoverRelay, clientID, pairingID, hostId);
    }

    public ConnectionEditorConnection withHostId(String value) throws ConnectionEditorFailure {
        if (java.util.Objects.equals(hostId, value)) return this;
        if (hostId != null || relay != null || token.isEmpty() || !RuntimeHostText.uuid(value)
                || !value.equals(RuntimeHostText.lower(value))) {
            throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        }
        return new ConnectionEditorConnection(id, label, url, token, lastUsedAt, relay, editorVersion,
            authorizationID, transportID, failoverRelay, clientID, pairingID, value);
    }

    public ConnectionEditorConnection withBackup(ConnectionEditorRelay backup, String client, String pairing)
            throws ConnectionEditorFailure {
        if (backup == null && client == null && pairing == null) return this;
        if (relay != null || failoverRelay != null || backup == null || !backup.validBackup(client, pairing)
                || !ConnectionEditorRecords.origin(url).equals(url) || token.isEmpty()) {
            throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        }
        return new ConnectionEditorConnection(id, label, url, token, lastUsedAt, null, editorVersion,
            authorizationID, transportID, backup, client, pairing, hostId);
    }

    public ConnectionEditorConnection relayCandidate() {
        if (relay != null || failoverRelay == null) return null;
        return new ConnectionEditorConnection(id, label, url, token, lastUsedAt, failoverRelay, editorVersion,
            authorizationID, transportID, failoverRelay, clientID, pairingID, hostId);
    }

    boolean matchesBackup(ConnectionEditorConnection other) {
        return sameBackupIdentity(other) && editorVersion != null && editorVersion.equals(other.editorVersion);
    }

    public boolean sameBackupIdentity(ConnectionEditorConnection other) {
        return other != null && failoverRelay != null && failoverRelay.equals(other.failoverRelay)
            && clientID.equals(other.clientID) && pairingID.equals(other.pairingID)
            && java.util.Objects.equals(hostId, other.hostId)
            && id.equals(other.id) && url.equals(other.url) && token.equals(other.token)
            && authorizationID != null && authorizationID.equals(other.authorizationID)
            && transportID != null && transportID.equals(other.transportID);
    }

    public Map<String, Object> publicValue() {
        Map<String, Object> value = new LinkedHashMap<>();
        value.put("id", id);
        value.put("label", label);
        value.put("url", relay != null && failoverRelay == null ? relay.relayUrl : url);
        value.put("transport", relay == null ? "direct" : "relay");
        value.put("lastUsedAt", lastUsedAt);
        if (authorizationID != null) value.put("authorizationID", authorizationID);
        if (transportID != null) value.put("transportID", transportID);
        return value;
    }

    public Map<String, Object> editorValue() {
        Map<String, Object> value = publicValue();
        value.put("version", editorVersion);
        return value;
    }

    public Map<String, Object> encode() {
        Map<String, Object> value = new LinkedHashMap<>();
        value.put("id", id);
        value.put("label", label);
        value.put("url", url);
        value.put("token", token);
        if (hostId != null) value.put("hostId", hostId);
        value.put("lastUsedAt", lastUsedAt);
        if (failoverRelay != null) {
            value.put("failoverRelay", failoverRelay.encode());
            value.put("clientID", clientID);
            value.put("pairingID", pairingID);
        } else if (relay != null) value.put("relay", relay.encode());
        if (editorVersion != null) value.put("editorVersion", editorVersion);
        if (authorizationID != null) value.put("authorizationID", authorizationID);
        if (transportID != null) value.put("transportID", transportID);
        return value;
    }

    public static ConnectionEditorConnection decode(Object value) throws ConnectionEditorFailure {
        Map<String, Object> fields = RuntimeBridgeJson.object(value);
        if (fields == null) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        for (String key : fields.keySet()) {
            boolean allowed = "id".equals(key) || "label".equals(key) || "url".equals(key) || "token".equals(key)
                || "lastUsedAt".equals(key) || "relay".equals(key) || "editorVersion".equals(key)
                || "authorizationID".equals(key) || "transportID".equals(key) || "hostId".equals(key)
                || "failoverRelay".equals(key) || "clientID".equals(key) || "pairingID".equals(key);
            if (!allowed) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        }
        Object id = fields.get("id");
        Object label = fields.get("label");
        Object url = fields.get("url");
        Object token = fields.get("token");
        Object lastUsedAt = fields.get("lastUsedAt");
        if (!(id instanceof String) || ((String) id).isEmpty()) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        if (!(label instanceof String)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        if (!(url instanceof String)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        if (!(token instanceof String)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        Double used = RuntimeBridgeJson.number(lastUsedAt);
        if (used == null || !Double.isFinite(used)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        ConnectionEditorRelay relay = fields.containsKey("relay") ? ConnectionEditorRelay.decode(fields.get("relay")) : null;
        String editorVersion = optionalString(fields, "editorVersion");
        String authorizationID = optionalString(fields, "authorizationID");
        String transportID = optionalString(fields, "transportID");
        // The stored origin must still be canonical, otherwise the partition identity drifts.
        ConnectionEditorTransport.from((String) url, relay);
        ConnectionEditorConnection connection = new ConnectionEditorConnection((String) id, (String) label, (String) url, (String) token, used, relay,
            editorVersion, authorizationID, transportID);
        if (fields.containsKey("hostId")) {
            if (!(fields.get("hostId") instanceof String)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
            connection = connection.withHostId((String) fields.get("hostId"));
        }
        if (!fields.containsKey("failoverRelay") && !fields.containsKey("clientID") && !fields.containsKey("pairingID")) return connection;
        return connection.withBackup(ConnectionEditorRelay.decode(fields.get("failoverRelay")),
            optionalString(fields, "clientID"), optionalString(fields, "pairingID"));
    }

    private static String optionalString(Map<String, Object> fields, String key) throws ConnectionEditorFailure {
        Object value = fields.get(key);
        if (value == null) return null;
        if (!(value instanceof String)) throw new ConnectionEditorFailure(ConnectionEditorFailure.INVALID);
        return (String) value;
    }
}
