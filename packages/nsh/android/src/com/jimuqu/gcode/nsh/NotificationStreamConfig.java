package com.jimuqu.gcode.nsh;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.LinkedHashSet;
import java.util.Objects;

/**
 * In-memory snapshot of the selected Host for Android's background notification stream.
 * Credentials never leave process memory and are never written to Intent extras or disk.
 */
public final class NotificationStreamConfig {
    public static final class Destination {
        public final String kind;
        public final String id;
        public final String projectID;

        public Destination(String kind, String id, String projectID) {
            this.kind = kind;
            this.id = id;
            this.projectID = projectID;
        }
    }

    public final String connectionID;
    public final String authorizationID;
    public final String hostId;
    public final String baseUrl;
    public final String token;
    public final ConnectionEditorRelay relay;
    public final String language;
    public final boolean preferRelay;

    public NotificationStreamConfig(String connectionID, String authorizationID, String baseUrl, String token,
                                    ConnectionEditorRelay relay, String language, boolean preferRelay, String hostId) {
        this.connectionID = connectionID;
        this.authorizationID = authorizationID;
        this.hostId = hostId;
        this.baseUrl = baseUrl == null ? "" : baseUrl;
        this.token = token == null ? "" : token;
        this.relay = relay;
        this.language = NotificationPolicy.LANGUAGES.contains(language) ? language : "en";
        this.preferRelay = preferRelay;
    }

    public boolean sameScope(String hostID, String authID) {
        return Objects.equals(connectionID, hostID) && Objects.equals(authorizationID, authID);
    }

    public static NotificationStreamConfig switchRoute(NotificationStreamConfig previous, NotificationStreamConfig route) {
        if (previous == null || route == null || !previous.sameScope(route.connectionID, route.authorizationID)
                || !Objects.equals(previous.hostId, route.hostId)
                || !Objects.equals(previous.token, route.token)) return previous;
        NotificationStreamConfig next = new NotificationStreamConfig(previous.connectionID, previous.authorizationID,
                route.baseUrl, previous.token, route.relay, previous.language, route.preferRelay, previous.hostId);
        return next.sameConfig(previous) ? previous : next;
    }

    public static final class Cursor {
        private final LinkedHashSet<String> delivered = new LinkedHashSet<>();
        private String id = "";

        public String id() { return id; }

        public void ready(String value) {
            if (value != null && !value.isEmpty()) id = value;
        }

        public boolean admit(String value) {
            if (value == null || value.isEmpty() || id.equals(value) || !delivered.add(value)) return false;
            id = value;
            if (delivered.size() > 512) delivered.remove(delivered.iterator().next());
            return true;
        }
    }

    public boolean sameConfig(NotificationStreamConfig other) {
        if (other == null) return false;
        return Objects.equals(connectionID, other.connectionID)
                && Objects.equals(authorizationID, other.authorizationID)
                && Objects.equals(hostId, other.hostId)
                && Objects.equals(baseUrl, other.baseUrl)
                && Objects.equals(token, other.token)
                && Objects.equals(relay, other.relay)
                && Objects.equals(language, other.language)
                && preferRelay == other.preferRelay;
    }

    /** Parse an incoming `/api/notifications/native-stream` event into a safe route destination. */
    public static Destination destinationFromEvent(Map<String, Object> event) {
        if (event == null) return null;
        String taskID = stringField(event, "taskID");
        String projectID = stringField(event, "projectID");
        if (taskID != null && projectID != null
                && NotificationPolicy.identifier(taskID) && NotificationPolicy.identifier(projectID)) {
            return new Destination("schedule", taskID, projectID);
        }
        String assistantID = stringField(event, "assistantID");
        if (assistantID != null && NotificationPolicy.identifier(assistantID)) {
            return new Destination("assistant", assistantID, null);
        }
        String sessionId = stringField(event, "sessionId");
        if (sessionId == null) sessionId = stringField(event, "sessionID");
        if (sessionId != null && NotificationPolicy.identifier(sessionId) && !"live".equals(sessionId)) {
            return new Destination("session", sessionId, null);
        }
        return null;
    }

    private static String stringField(Map<String, Object> map, String key) {
        Object raw = map.get(key);
        if (!(raw instanceof String)) return null;
        String trimmed = ((String) raw).trim();
        return trimmed.isEmpty() ? null : trimmed;
    }

    /** Localized status and alert copy for Android's background notification service. */
    public static Map<String, String> labels(String language) {
        Map<String, String> out = new LinkedHashMap<>();
        if ("zh-CN".equals(language)) {
            out.put("service", "GCode 通知服务");
            out.put("connected", "已连接到 GCode");
            out.put("connecting", "正在连接 GCode…");
            out.put("reconnecting", "正在重新连接 GCode…");
            out.put("auth", "需要重新授权 GCode");
            out.put("gap", "离线期间有新动态，打开 GCode 查看。");
            out.put("error", "出现错误");
        } else if ("zh-TW".equals(language)) {
            out.put("service", "GCode 通知服務");
            out.put("connected", "已連線至 GCode");
            out.put("connecting", "正在連線至 GCode…");
            out.put("reconnecting", "正在重新連線至 GCode…");
            out.put("auth", "需要重新授權 GCode");
            out.put("gap", "離線期間有新動態，開啟 GCode 查看。");
            out.put("error", "發生錯誤");
        } else if ("ja".equals(language)) {
            out.put("service", "GCode 通知サービス");
            out.put("connected", "GCode に接続済み");
            out.put("connecting", "GCode に接続中…");
            out.put("reconnecting", "GCode に再接続中…");
            out.put("auth", "GCode の再認証が必要です");
            out.put("gap", "オフライン中に更新がありました。GCode を開いて確認してください。");
            out.put("error", "エラーが発生しました");
        } else if ("ko".equals(language)) {
            out.put("service", "GCode 알림 서비스");
            out.put("connected", "GCode에 연결됨");
            out.put("connecting", "GCode에 연결 중…");
            out.put("reconnecting", "GCode에 다시 연결 중…");
            out.put("auth", "GCode 재인증이 필요합니다");
            out.put("gap", "오프라인 동안 새 업데이트가 있습니다. GCode를 열어 확인하세요.");
            out.put("error", "오류가 발생했습니다");
        } else if ("fr".equals(language)) {
            out.put("service", "Notifications GCode");
            out.put("connected", "Connecté à GCode");
            out.put("connecting", "Connexion à GCode…");
            out.put("reconnecting", "Reconnexion à GCode…");
            out.put("auth", "Réautorisation GCode requise");
            out.put("gap", "Nouvelles mises à jour hors ligne. Ouvrez GCode pour consulter.");
            out.put("error", "Une erreur est survenue");
        } else if ("es".equals(language)) {
            out.put("service", "Notificaciones de GCode");
            out.put("connected", "Conectado a GCode");
            out.put("connecting", "Conectando con GCode…");
            out.put("reconnecting", "Reconectando con GCode…");
            out.put("auth", "Se requiere volver a autorizar GCode");
            out.put("gap", "Hubo novedades sin conexión. Abre GCode para verlas.");
            out.put("error", "Algo salió mal");
        } else if ("pl".equals(language)) {
            out.put("service", "Powiadomienia GCode");
            out.put("connected", "Połączono z GCode");
            out.put("connecting", "Łączenie z GCode…");
            out.put("reconnecting", "Ponowne łączenie z GCode…");
            out.put("auth", "Wymagana ponowna autoryzacja GCode");
            out.put("gap", "Nowe aktualizacje w trybie offline. Otwórz GCode.");
            out.put("error", "Wystąpił błąd");
        } else if ("pt-BR".equals(language)) {
            out.put("service", "Notificações do GCode");
            out.put("connected", "Conectado ao GCode");
            out.put("connecting", "Conectando ao GCode…");
            out.put("reconnecting", "Reconectando ao GCode…");
            out.put("auth", "Reautorização do GCode necessária");
            out.put("gap", "Novidades enquanto offline. Abra o GCode para ver.");
            out.put("error", "Algo deu errado");
        } else if ("uk".equals(language)) {
            out.put("service", "Сповіщення GCode");
            out.put("connected", "Підключено до GCode");
            out.put("connecting", "Підключення до GCode…");
            out.put("reconnecting", "Повторне підключення до GCode…");
            out.put("auth", "Потрібна повторна авторизація GCode");
            out.put("gap", "Є нові події офлайн. Відкрийте GCode для перегляду.");
            out.put("error", "Сталася помилка");
        } else {
            out.put("service", "GCode Notifications");
            out.put("connected", "Connected to GCode");
            out.put("connecting", "Connecting to GCode…");
            out.put("reconnecting", "Reconnecting to GCode…");
            out.put("auth", "GCode authorization required");
            out.put("gap", "New updates arrived while offline. Open GCode to view.");
            out.put("error", "Something went wrong");
        }
        return out;
    }

    @Override
    public String toString() {
        return "NotificationStreamConfig{connectionID=" + connectionID + ", relay=" + (relay != null) + "}";
    }
}
