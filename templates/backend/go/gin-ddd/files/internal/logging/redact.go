package logging

import (
	"encoding/json"
	"slices"
	"strings"

	"go.uber.org/zap"
	"go.uber.org/zap/zapcore"
)

// Censored replaces the value of a secret-looking field.
const Censored = "[REDACTED]"

// droppedKeys are credential headers: a field with one of these names is left
// out of the line entirely.
var droppedKeys = []string{"authorization", "cookie", "set_cookie", "x_api_key", "proxy_authorization"}

// censoredKeys keep their key, but their value is replaced with Censored.
var censoredKeys = []string{"password", "token", "access_token", "refresh_token", "secret", "otp", "api_key"}

// redactingCore applies the log baseline's redaction to every field before the
// wrapped core encodes it. Keys match in any case and at any depth, a dotted
// key such as user.password matches on its last segment, and '-' matches '_'.
type redactingCore struct {
	zapcore.Core
}

func (c redactingCore) With(fields []zapcore.Field) zapcore.Core {
	return redactingCore{Core: c.Core.With(redactFields(fields))}
}

func (c redactingCore) Check(entry zapcore.Entry, checked *zapcore.CheckedEntry) *zapcore.CheckedEntry {
	if c.Enabled(entry.Level) {
		return checked.AddCore(entry, c)
	}

	return checked
}

func (c redactingCore) Write(entry zapcore.Entry, fields []zapcore.Field) error {
	return c.Core.Write(entry, redactFields(fields))
}

type keyRule int

const (
	keepKey keyRule = iota
	dropKey
	censorKey
)

func ruleFor(key string) keyRule {
	name := strings.ReplaceAll(strings.ToLower(key), "-", "_")
	if index := strings.LastIndexByte(name, '.'); index >= 0 {
		name = name[index+1:]
	}

	switch {
	case slices.Contains(droppedKeys, name):
		return dropKey
	case slices.Contains(censoredKeys, name):
		return censorKey
	default:
		return keepKey
	}
}

func redactFields(fields []zapcore.Field) []zapcore.Field {
	redacted := make([]zapcore.Field, 0, len(fields))

	for _, field := range fields {
		switch ruleFor(field.Key) {
		case dropKey:
			continue
		case censorKey:
			redacted = append(redacted, zap.String(field.Key, Censored))

			continue
		case keepKey:
		}

		redacted = append(redacted, redactNested(field)...)
	}

	return redacted
}

// structuredTypes are the field types that can hold nested keys.
var structuredTypes = []zapcore.FieldType{
	zapcore.ReflectType,
	zapcore.ObjectMarshalerType,
	zapcore.ArrayMarshalerType,
	zapcore.InlineMarshalerType,
}

// redactNested walks structured values (maps, structs, slices, and zap
// object or array marshalers) and returns them with nested keys redacted.
func redactNested(field zapcore.Field) []zapcore.Field {
	if !slices.Contains(structuredTypes, field.Type) {
		return []zapcore.Field{field}
	}

	encoder := zapcore.NewMapObjectEncoder()
	field.AddTo(encoder)

	keys := make([]string, 0, len(encoder.Fields))
	for key := range encoder.Fields {
		keys = append(keys, key)
	}

	slices.Sort(keys)

	redacted := make([]zapcore.Field, 0, len(keys))

	for _, key := range keys {
		switch ruleFor(key) {
		case dropKey:
			continue
		case censorKey:
			redacted = append(redacted, zap.String(key, Censored))
		case keepKey:
			redacted = append(redacted, zap.Any(key, Redact(encoder.Fields[key])))
		}
	}

	return redacted
}

// Redact returns value as plain JSON data with secret keys censored and
// credential headers removed at every depth. The logger already applies it to
// every field; use it for data that leaves the process another way.
func Redact(value any) any {
	// A JSON round trip turns structs and typed maps into maps whose keys are
	// the names that would be logged.
	encoded, err := json.Marshal(value)
	if err != nil {
		return Censored
	}

	var decoded any
	if err := json.Unmarshal(encoded, &decoded); err != nil {
		return Censored
	}

	return redactDecoded(decoded)
}

func redactDecoded(value any) any {
	switch typed := value.(type) {
	case map[string]any:
		redacted := make(map[string]any, len(typed))

		for key, nested := range typed {
			switch ruleFor(key) {
			case dropKey:
			case censorKey:
				redacted[key] = Censored
			case keepKey:
				redacted[key] = redactDecoded(nested)
			}
		}

		return redacted
	case []any:
		redacted := make([]any, len(typed))
		for index, nested := range typed {
			redacted[index] = redactDecoded(nested)
		}

		return redacted
	default:
		return value
	}
}
