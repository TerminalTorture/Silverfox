package org.silverfox.mobile;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Minimal, zero-dependency RFC 8259 JSON parser and serializer compatible with Java 8
 * on both Android (API 26+) and standard host JVMs.
 */
public final class Json {
    private Json() {
    }

    public static final class JsonException extends RuntimeException {
        public JsonException(String message) {
            super(message);
        }

        public JsonException(String message, Throwable cause) {
            super(message, cause);
        }
    }

    public static Object parse(String text) {
        if (text == null) {
            throw new JsonException("JSON input is null");
        }
        Parser parser = new Parser(text);
        Object value = parser.parseValue();
        parser.skipWhitespace();
        if (parser.pos != parser.len) {
            throw new JsonException("Unexpected trailing character at offset " + parser.pos);
        }
        return value;
    }

    @SuppressWarnings("unchecked")
    public static Map<String, Object> parseObject(String text) {
        Object val = parse(text);
        if (!(val instanceof Map)) {
            throw new JsonException("Expected top-level JSON object");
        }
        return (Map<String, Object>) val;
    }

    @SuppressWarnings("unchecked")
    public static Map<String, Object> asObject(Object val, String context) {
        if (!(val instanceof Map)) {
            throw new JsonException("Expected JSON object for " + context);
        }
        return (Map<String, Object>) val;
    }

    @SuppressWarnings("unchecked")
    public static List<Object> asArray(Object val, String context) {
        if (!(val instanceof List)) {
            throw new JsonException("Expected JSON array for " + context);
        }
        return (List<Object>) val;
    }

    public static String reqString(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (!(v instanceof String)) {
            throw new JsonException("Missing or non-string field: " + key);
        }
        return (String) v;
    }

    public static String optString(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (v == null) {
            return null;
        }
        if (!(v instanceof String)) {
            throw new JsonException("Field is not a string or null: " + key);
        }
        return (String) v;
    }

    public static boolean reqBoolean(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (!(v instanceof Boolean)) {
            throw new JsonException("Missing or non-boolean field: " + key);
        }
        return ((Boolean) v).booleanValue();
    }

    public static int reqInt(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (!(v instanceof Number)) {
            throw new JsonException("Missing or non-numeric field: " + key);
        }
        double d = ((Number) v).doubleValue();
        if (!Double.isFinite(d) || d != Math.rint(d) || d < Integer.MIN_VALUE || d > Integer.MAX_VALUE) {
            throw new JsonException("Field is not a 32-bit integer: " + key);
        }
        return (int) d;
    }

    public static double reqDouble(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (!(v instanceof Number)) {
            throw new JsonException("Missing or non-numeric field: " + key);
        }
        double d = ((Number) v).doubleValue();
        if (!Double.isFinite(d)) {
            throw new JsonException("Field is not finite: " + key);
        }
        return d;
    }

    public static Double optDouble(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (v == null) {
            return null;
        }
        if (!(v instanceof Number)) {
            throw new JsonException("Field is not a number or null: " + key);
        }
        double d = ((Number) v).doubleValue();
        if (!Double.isFinite(d)) {
            throw new JsonException("Field is not finite: " + key);
        }
        return Double.valueOf(d);
    }

    public static List<String> reqStringList(Map<String, Object> obj, String key) {
        List<Object> raw = asArray(obj.get(key), key);
        List<String> out = new ArrayList<String>(raw.size());
        for (int i = 0; i < raw.size(); i++) {
            Object item = raw.get(i);
            if (!(item instanceof String)) {
                throw new JsonException("Non-string element in array " + key + " at index " + i);
            }
            out.add((String) item);
        }
        return Collections.unmodifiableList(out);
    }

    public static double[] optDoubleArray(Map<String, Object> obj, String key) {
        Object v = obj.get(key);
        if (v == null) {
            return null;
        }
        List<Object> raw = asArray(v, key);
        double[] out = new double[raw.size()];
        for (int i = 0; i < raw.size(); i++) {
            Object item = raw.get(i);
            if (!(item instanceof Number)) {
                throw new JsonException("Non-numeric element in array " + key + " at index " + i);
            }
            double d = ((Number) item).doubleValue();
            if (!Double.isFinite(d)) {
                throw new JsonException("Non-finite number in array " + key + " at index " + i);
            }
            out[i] = d;
        }
        return out;
    }

    public static Map<String, String> reqStringMap(Map<String, Object> obj, String key) {
        Map<String, Object> raw = asObject(obj.get(key), key);
        Map<String, String> out = new LinkedHashMap<String, String>(raw.size());
        for (Map.Entry<String, Object> entry : raw.entrySet()) {
            Object val = entry.getValue();
            if (val == null) {
                out.put(entry.getKey(), "");
            } else if (val instanceof String) {
                out.put(entry.getKey(), (String) val);
            } else {
                out.put(entry.getKey(), String.valueOf(val));
            }
        }
        return Collections.unmodifiableMap(out);
    }

    public static String stringify(Object value) {
        StringBuilder sb = new StringBuilder(128);
        writeValue(sb, value);
        return sb.toString();
    }

    @SuppressWarnings("unchecked")
    private static void writeValue(StringBuilder sb, Object value) {
        if (value == null) {
            sb.append("null");
        } else if (value instanceof String) {
            writeString(sb, (String) value);
        } else if (value instanceof Boolean) {
            sb.append(((Boolean) value).booleanValue() ? "true" : "false");
        } else if (value instanceof Integer || value instanceof Long) {
            sb.append(value.toString());
        } else if (value instanceof Number) {
            double d = ((Number) value).doubleValue();
            if (!Double.isFinite(d)) {
                throw new JsonException("Cannot serialize non-finite number: " + d);
            }
            if (d == 0.0) {
                sb.append("0");
            } else {
                sb.append(Double.toString(d));
            }
        } else if (value instanceof Map) {
            Map<String, Object> map = (Map<String, Object>) value;
            sb.append('{');
            Iterator<Map.Entry<String, Object>> it = map.entrySet().iterator();
            while (it.hasNext()) {
                Map.Entry<String, Object> entry = it.next();
                writeString(sb, entry.getKey());
                sb.append(':');
                writeValue(sb, entry.getValue());
                if (it.hasNext()) {
                    sb.append(',');
                }
            }
            sb.append('}');
        } else if (value instanceof List) {
            List<Object> list = (List<Object>) value;
            sb.append('[');
            for (int i = 0; i < list.size(); i++) {
                if (i > 0) {
                    sb.append(',');
                }
                writeValue(sb, list.get(i));
            }
            sb.append(']');
        } else {
            throw new JsonException("Unsupported JSON value type: " + value.getClass().getName());
        }
    }

    private static void writeString(StringBuilder sb, String s) {
        sb.append('"');
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"':
                    sb.append("\\\"");
                    break;
                case '\\':
                    sb.append("\\\\");
                    break;
                case '\b':
                    sb.append("\\b");
                    break;
                case '\f':
                    sb.append("\\f");
                    break;
                case '\n':
                    sb.append("\\n");
                    break;
                case '\r':
                    sb.append("\\r");
                    break;
                case '\t':
                    sb.append("\\t");
                    break;
                default:
                    if (c < 0x20) {
                        sb.append(String.format("\\u%04x", Integer.valueOf(c)));
                    } else {
                        sb.append(c);
                    }
                    break;
            }
        }
        sb.append('"');
    }

    private static final class Parser {
        private final String s;
        private final int len;
        private int pos;

        Parser(String s) {
            this.s = s;
            this.len = s.length();
            this.pos = 0;
        }

        void skipWhitespace() {
            while (pos < len) {
                char c = s.charAt(pos);
                if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
                    pos++;
                } else {
                    break;
                }
            }
        }

        Object parseValue() {
            skipWhitespace();
            if (pos >= len) {
                throw new JsonException("Unexpected end of JSON input");
            }
            char c = s.charAt(pos);
            switch (c) {
                case '{':
                    return parseObject();
                case '[':
                    return parseArray();
                case '"':
                    return parseString();
                case 't':
                    expectLiteral("true");
                    return Boolean.TRUE;
                case 'f':
                    expectLiteral("false");
                    return Boolean.FALSE;
                case 'n':
                    expectLiteral("null");
                    return null;
                default:
                    if (c == '-' || (c >= '0' && c <= '9')) {
                        return parseNumber();
                    }
                    throw new JsonException("Unexpected character '" + c + "' at offset " + pos);
            }
        }

        private Map<String, Object> parseObject() {
            pos++; // '{'
            skipWhitespace();
            Map<String, Object> map = new LinkedHashMap<String, Object>();
            if (pos < len && s.charAt(pos) == '}') {
                pos++;
                return map;
            }
            while (true) {
                skipWhitespace();
                if (pos >= len || s.charAt(pos) != '"') {
                    throw new JsonException("Expected object key string at offset " + pos);
                }
                String key = parseString();
                skipWhitespace();
                if (pos >= len || s.charAt(pos) != ':') {
                    throw new JsonException("Expected ':' after key at offset " + pos);
                }
                pos++;
                Object val = parseValue();
                map.put(key, val);
                skipWhitespace();
                if (pos >= len) {
                    throw new JsonException("Unterminated JSON object");
                }
                char c = s.charAt(pos);
                if (c == '}') {
                    pos++;
                    return map;
                }
                if (c != ',') {
                    throw new JsonException("Expected ',' or '}' in object at offset " + pos);
                }
                pos++;
            }
        }

        private List<Object> parseArray() {
            pos++; // '['
            skipWhitespace();
            List<Object> list = new ArrayList<Object>();
            if (pos < len && s.charAt(pos) == ']') {
                pos++;
                return list;
            }
            while (true) {
                list.add(parseValue());
                skipWhitespace();
                if (pos >= len) {
                    throw new JsonException("Unterminated JSON array");
                }
                char c = s.charAt(pos);
                if (c == ']') {
                    pos++;
                    return list;
                }
                if (c != ',') {
                    throw new JsonException("Expected ',' or ']' in array at offset " + pos);
                }
                pos++;
            }
        }

        private String parseString() {
            pos++; // opening '"'
            StringBuilder sb = new StringBuilder();
            while (pos < len) {
                char c = s.charAt(pos++);
                if (c == '"') {
                    return sb.toString();
                }
                if (c < 0x20) {
                    throw new JsonException("Unescaped control character in string at offset " + (pos - 1));
                }
                if (c == '\\') {
                    if (pos >= len) {
                        throw new JsonException("Unterminated escape sequence");
                    }
                    char esc = s.charAt(pos++);
                    switch (esc) {
                        case '"':
                            sb.append('"');
                            break;
                        case '\\':
                            sb.append('\\');
                            break;
                        case '/':
                            sb.append('/');
                            break;
                        case 'b':
                            sb.append('\b');
                            break;
                        case 'f':
                            sb.append('\f');
                            break;
                        case 'n':
                            sb.append('\n');
                            break;
                        case 'r':
                            sb.append('\r');
                            break;
                        case 't':
                            sb.append('\t');
                            break;
                        case 'u':
                            if (pos + 4 > len) {
                                throw new JsonException("Incomplete unicode escape at offset " + pos);
                            }
                            int code = 0;
                            for (int i = 0; i < 4; i++) {
                                int d = Character.digit(s.charAt(pos + i), 16);
                                if (d < 0) {
                                    throw new JsonException("Invalid hex digit in unicode escape at offset " + (pos + i));
                                }
                                code = (code << 4) | d;
                            }
                            pos += 4;
                            sb.append((char) code);
                            break;
                        default:
                            throw new JsonException("Invalid escape '\\" + esc + "' at offset " + (pos - 1));
                    }
                } else {
                    sb.append(c);
                }
            }
            throw new JsonException("Unterminated string literal");
        }

        private Number parseNumber() {
            int start = pos;
            if (s.charAt(pos) == '-') {
                pos++;
            }
            if (pos >= len) {
                throw new JsonException("Incomplete number at offset " + start);
            }
            if (s.charAt(pos) == '0') {
                pos++;
            } else if (s.charAt(pos) >= '1' && s.charAt(pos) <= '9') {
                while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                    pos++;
                }
            } else {
                throw new JsonException("Invalid number at offset " + start);
            }
            boolean isFloat = false;
            if (pos < len && s.charAt(pos) == '.') {
                isFloat = true;
                pos++;
                if (pos >= len || s.charAt(pos) < '0' || s.charAt(pos) > '9') {
                    throw new JsonException("Invalid fractional number at offset " + start);
                }
                while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                    pos++;
                }
            }
            if (pos < len && (s.charAt(pos) == 'e' || s.charAt(pos) == 'E')) {
                isFloat = true;
                pos++;
                if (pos < len && (s.charAt(pos) == '+' || s.charAt(pos) == '-')) {
                    pos++;
                }
                if (pos >= len || s.charAt(pos) < '0' || s.charAt(pos) > '9') {
                    throw new JsonException("Invalid exponent in number at offset " + start);
                }
                while (pos < len && s.charAt(pos) >= '0' && s.charAt(pos) <= '9') {
                    pos++;
                }
            }
            String numStr = s.substring(start, pos);
            try {
                if (!isFloat) {
                    return Long.valueOf(Long.parseLong(numStr));
                }
            } catch (NumberFormatException ignored) {
                // Fall through to double for integers exceeding 64-bit range
            }
            try {
                double d = Double.parseDouble(numStr);
                if (!Double.isFinite(d)) {
                    throw new JsonException("Number out of finite range: " + numStr);
                }
                return Double.valueOf(d);
            } catch (NumberFormatException e) {
                throw new JsonException("Malformed number: " + numStr, e);
            }
        }

        private void expectLiteral(String literal) {
            if (!s.startsWith(literal, pos)) {
                throw new JsonException("Expected '" + literal + "' at offset " + pos);
            }
            pos += literal.length();
        }
    }
}
