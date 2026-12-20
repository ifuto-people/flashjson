package flashjson

import (
	"os"
	"testing"
)

func TestGoldenJsonbin(t *testing.T) {
	raw, err := os.ReadFile("../../target/golden.jsonbin")
	if err != nil {
		t.Fatal(err)
	}
	v, err := DecodeJsonbin(raw)
	if err != nil {
		t.Fatal(err)
	}
	m := v.(map[string]any)
	if m["name"] != "flashjson_id" {
		t.Fatalf("%v", m)
	}
	def, err := os.ReadFile("../../target/golden.deflate.jsonbin")
	if err != nil {
		t.Fatal(err)
	}
	v, err = DecodeJsonbin(def)
	if err != nil {
		t.Fatal(err)
	}
	if v.(map[string]any)["name"] != "flashjson_id" {
		t.Fatal(v)
	}
	for _, name := range []string{"../../target/golden.zstd.jsonbin", "../../target/golden.lz4.jsonbin"} {
		raw, err := os.ReadFile(name)
		if err != nil {
			t.Fatal(err)
		}
		v, err := DecodeJsonbin(raw)
		if err != nil {
			t.Fatal(err)
		}
		if v.(map[string]any)["name"] != "flashjson_id" {
			t.Fatal(v)
		}
	}
	parsed, err := Parse(`{"a":1,"b":[true,null]}`)
	if err != nil {
		t.Fatal(err)
	}
	if parsed.(map[string]any)["a"] != 1 {
		t.Fatal(parsed)
	}
}
