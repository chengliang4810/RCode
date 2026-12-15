package com.jimuqu.gcode.nsh;

import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.List;
import java.util.Map;

final class PairingIdentity {
    private PairingIdentity() {}

    static Map<String, Object> decode(String input) throws RuntimeBridgeFailure {
        int start = 0, end = input.length();
        while (start < end && whitespace(input.charAt(start))) start++;
        while (end > start && whitespace(input.charAt(end - 1))) end--;
        String link = input.substring(start, end);
        int query = link.indexOf('?');
        if (link.length() > 16_384 || query < 0) throw invalidLink();
        String origin = link.substring(0, query);
        if (!"gcode://connect".equalsIgnoreCase(origin) && !"gcode://connect/".equalsIgnoreCase(origin)) {
            throw invalidLink();
        }
        String[] parts = link.substring(query + 1).split("&", -1);
        if (parts.length != 2) throw invalidLink();
        String field = "v=2".equals(parts[0]) ? parts[1] : "v=2".equals(parts[1]) ? parts[0] : "";
        if (!field.matches("p=[A-Za-z0-9_-]+")) throw invalidLink();
        try {
            byte[] data = Base64.getUrlDecoder().decode(field.substring(2));
            return RuntimeBridgeJson.object(RuntimeBridgeJson.parse(new String(data, StandardCharsets.UTF_8)));
        } catch (IllegalArgumentException | RuntimeBridgeFailure invalid) {
            throw invalidLink();
        }
    }

    private static boolean whitespace(char c) {
        return Character.isSpaceChar(c) || (c >= '\t' && c <= '\r') || c == '\uFEFF';
    }

    private static RuntimeBridgeFailure invalidLink() {
        return new RuntimeBridgeFailure("invalid_pairing", "无效的配对链接");
    }

    static String expected(Map<String, Object> payload, List<Map<String, Object>> candidates) throws RuntimeBridgeFailure {
        Object value = payload.get("serverId");
        if (!(value instanceof String)) throw new RuntimeBridgeFailure("invalid_pairing", "无效的配对内容");
        String id = (String) value;
        if (id.isEmpty() || !RuntimeHostText.printableAscii(id)) {
            throw new RuntimeBridgeFailure("invalid_pairing", "无效的配对内容");
        }
        for (Map<String, Object> candidate : candidates) {
            if ("relay".equals(candidate.get("type")) && !id.equals(candidate.get("serverId"))) {
                throw new RuntimeBridgeFailure("invalid_pairing", "无效的 Relay 配对信息");
            }
        }
        return id;
    }

    static void verifyHealth(int status, Object body, String expectedServer) throws RuntimeBridgeFailure {
        Map<String, Object> health = RuntimeBridgeJson.object(body);
        if (status != 200 || health == null || !"ok".equals(health.get("status"))) {
            throw new RuntimeBridgeFailure("host_unavailable", "Host 健康检查失败 (" + status + ")");
        }
        if (!expectedServer.equals(health.get("serverId"))) {
            throw new RuntimeBridgeFailure("host_mismatch", "Host 身份与配对链接不一致");
        }
    }
}
