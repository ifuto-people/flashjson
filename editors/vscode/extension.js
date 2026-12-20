const vscode = require("vscode");
const fj = require("./vendor/flashjson.js");

function activate(context) {
  const diagnostics = vscode.languages.createDiagnosticCollection("flashjson");
  context.subscriptions.push(diagnostics);

  const refresh = (doc) => {
    if (!doc) return;
    if (doc.languageId !== "flashjson" && !/\.json$/i.test(doc.fileName)) return;
    try {
      fj.parse(doc.getText());
      diagnostics.set(doc.uri, []);
    } catch (err) {
      const range = new vscode.Range(0, 0, 0, 1);
      diagnostics.set(doc.uri, [
        new vscode.Diagnostic(range, String((err && err.message) || err), vscode.DiagnosticSeverity.Error),
      ]);
    }
  };

  context.subscriptions.push(vscode.workspace.onDidOpenTextDocument(refresh));
  context.subscriptions.push(
    vscode.workspace.onDidChangeTextDocument((e) => refresh(e.document))
  );
  context.subscriptions.push(vscode.workspace.onDidSaveTextDocument(refresh));
  context.subscriptions.push(vscode.workspace.onDidCloseTextDocument((doc) => diagnostics.delete(doc.uri)));
  vscode.workspace.textDocuments.forEach(refresh);

  const formatDoc = (doc) => {
    const value = stripUnits(fj.parse(doc.getText()));
    const text = JSON.stringify(JSON.parse(fj.toJson(value)), null, 2) + "\n";
    const full = new vscode.Range(doc.positionAt(0), doc.positionAt(doc.getText().length));
    return [vscode.TextEdit.replace(full, text)];
  };

  context.subscriptions.push(
    vscode.languages.registerDocumentFormattingEditProvider("flashjson", {
      provideDocumentFormattingEdits: formatDoc,
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("flashjson.format", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      const edits = formatDoc(editor.document);
      if (!edits.length) return;
      await editor.edit((builder) => builder.replace(edits[0].range, edits[0].newText));
    })
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("flashjson.decodeBin", async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      const bytes = await vscode.workspace.fs.readFile(editor.document.uri);
      const value = fj.decodeJsonbin(bytes);
      const doc = await vscode.workspace.openTextDocument({
        language: "flashjson",
        content: fj.toJson(value) + "\n",
      });
      await vscode.window.showTextDocument(doc);
    })
  );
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
