<?php
require __DIR__ . '/flashjson.php';
$root = dirname(__DIR__, 2);
$golden = file_get_contents($root . '/target/golden.jsonbin');
$decoded = flashjson_decode_jsonbin($golden);
if ($decoded['a'] !== 1 || $decoded['name'] !== 'flashjson_id' || count($decoded['xs']) !== 20) {
    fwrite(STDERR, "golden mismatch\n");
    exit(1);
}
$deflated = flashjson_decode_jsonbin(file_get_contents($root . '/target/golden.deflate.jsonbin'));
if ($deflated['name'] !== 'flashjson_id') {
    fwrite(STDERR, "deflate mismatch\n");
    exit(1);
}
foreach (['golden.zstd.jsonbin', 'golden.lz4.jsonbin'] as $name) {
    $packed = flashjson_decode_jsonbin(file_get_contents($root . '/target/' . $name));
    if ($packed['name'] !== 'flashjson_id') {
        fwrite(STDERR, $name . " mismatch\n");
        exit(1);
    }
}
$parsed = flashjson_parse('{"a":1,"b":[true,null]}');
if ($parsed['a'] !== 1) {
    exit(1);
}
echo "php ok\n";
