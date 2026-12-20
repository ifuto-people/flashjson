using System;
using System.Collections.Generic;
using System.IO;

public static class Program
{
    public static int Main()
    {
        var root = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", ".."));
        var golden = File.ReadAllBytes(Path.Combine(root, "target", "golden.jsonbin"));
        var decoded = (Dictionary<string, object>)FlashJson.DecodeJsonbin(golden);
        if (!Equals(decoded["name"], "flashjson_id")) return 1;
        var deflated = (Dictionary<string, object>)FlashJson.DecodeJsonbin(File.ReadAllBytes(Path.Combine(root, "target", "golden.deflate.jsonbin")));
        if (!Equals(deflated["name"], "flashjson_id")) return 1;
        foreach (var name in new[] { "golden.zstd.jsonbin", "golden.lz4.jsonbin" })
        {
            var packed = (Dictionary<string, object>)FlashJson.DecodeJsonbin(File.ReadAllBytes(Path.Combine(root, "target", name)));
            if (!Equals(packed["name"], "flashjson_id")) return 1;
        }
        var parsed = (Dictionary<string, object>)FlashJson.Parse("{\"a\":1}");
        if (!Equals(parsed["a"], 1)) return 1;
        Console.WriteLine("csharp ok");
        return 0;
    }
}
