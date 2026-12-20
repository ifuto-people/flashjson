const vscode = require("vscode");
const path = require("path");
const fj = require(path.join(__dirname, "..", "..", "libs", "javascript", "flashjson.js"));

function activate(context) {
  const diagnostics = vscode.languages.createDiagnosticCollection("flashjson");
  context.subscriptions.push(diagnostics);

  const refresh = (doc) => {
    if (!doc || (doc.languageId !== "flashjson" && doc.languageId !== "json")) return;
    if (!/\.json$/i.test(doc.fileName) && doc.languageId !== "flashjson") return;
    try {
      fj.parse(doc.getText());
      diagnostics.set(doc.uri, []);
    } catch (err) {
      const range = new vscode.Range(0, 0, 0, 1);
      diagnostics.set(doc.uri, [new vscode.Diagnostic(range, String(err.message || err), vscode.DiagnosticSeverity.Error)]);
    }
  };

  context.subscriptions.push(vscode.workspace.onDidOpenTextDocument(refresh));
  context.subscriptions.push(vscode.workspace.onDidChangeTextDocument((e) => refresh(e.document)));
  context.subscriptions.push(vscode.workspace.onDidSaveTextDocument(refresh));
  vscode.workspace.textDocuments.forEach(refresh);

  context.subscriptions.push(vscode.languages.registerDocumentFormattingEditProvider("flashjson", {
    provideDocumentFormattingEdits(doc) {
      const value = fj.parse(doc.getText());
      const text = JSON.stringify(JSON.parse(fj.toJson(stripUnits(value))), null, 2) + "\n";
      const full = new vscode.Range(doc.positionAt(0), doc.positionAt(doc.getText().length));
      return [vscode.TextEdit.replace(full, text)];
    }
  }));

  context.subscriptions.push(vscode.commands.registerCommand("flashjson.decodeBin", async () => {
    const uri = vscode.window.activeTextEditor && vscode.window.activeTextEditor.document.uri;
    if (!uri) return;
    const bytes = await vscode.workspace.fs.readFile(uri);
    const value = fj.decodeJsonbin(bytes);
    const doc = await vscode.workspace.openTextDocument({ language: "flashjson", content: fj.toJson(value) + "\n" });
    await vscode.window.showTextDocument(doc);
  }));

  context.subscriptions.push(vscode.workspace.onDidOpenTextDocument(async (doc) => {
    if (!doc.fileName.endsWith(".jsonbin")) return;
    const bytes = await vscode.workspace.fs.readFile(doc.uri);
    const value = fj.decodeJsonbin(bytes);
    const text = await vscode.workspace.openTextDocument({ language: "flashjson", content: fj.toJson(value) + "\n" });
    await vscode.window.showTextDocument(text, { preview: true });
  }));
}

function stripUnits(value) {
  if (value && typeof value === "object" && "unit" in value && "value" in value) return value.value;
  if (Array.isArray(value)) return value.map(stripUnits);
  if (value && typeof value === "object") {
    const out = {};
    for (const k of Object.keys(value)) out[k] = stripUnits(value[k]);
    return out;
  }
  return value;
}

function deactivate() {}

module.exports = { activate, deactivate };
