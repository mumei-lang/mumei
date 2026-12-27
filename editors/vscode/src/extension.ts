import * as vscode from 'vscode';
import { LanguageClient, LanguageClientOptions, ServerOptions } from 'vscode-languageclient/node';

let client: LanguageClient | undefined;
let ceDecorationType: vscode.TextEditorDecorationType | undefined;
let leanDecorationType: vscode.TextEditorDecorationType | undefined;
let verificationDecorationType: vscode.TextEditorDecorationType | undefined;

export function activate(context: vscode.ExtensionContext) {
    const config = vscode.workspace.getConfiguration('mumei');
    const serverPath = config.get<string>('serverPath', 'mumei');
    const serverOptions: ServerOptions = {
        command: serverPath,
        args: ['lsp'],
    };
    const clientOptions: LanguageClientOptions = {
        documentSelector: [{ scheme: 'file', language: 'mumei' }],
        synchronize: {
            fileEvents: vscode.workspace.createFileSystemWatcher('**/*.mm'),
        },
    };
    client = new LanguageClient(
        'mumei-lsp',
        'Mumei Language Server',
        serverOptions,
        clientOptions
    );
    client.start();

    context.subscriptions.push(
        vscode.commands.registerCommand(
            'mumei.showIntentDrift',
            (uriArg: unknown, atomArg: unknown, scoreArg: unknown) => {
                showIntentDrift(uriArg, atomArg, scoreArg);
            }
        ),
        vscode.commands.registerCommand(
            'mumei.showSpecCodeMapping',
            (uriArg: unknown, atomArg: unknown, clauseArg: unknown) => {
                showSpecCodeMapping(uriArg, atomArg, clauseArg);
            }
        ),
        vscode.commands.registerCommand('mumei.showFailureExplainer', showFailureExplainer)
    );

    // Plan 10 (Task 5D): Counter-example inline ghost-text decoration.
    //   The Mumei LSP attaches Z3 counter-examples to verification diagnostics.
    //   We render them as italic, after-line ghost text right next to the
    //   error so users can see the violating concrete inputs without opening
    //   a side panel.
    ceDecorationType = vscode.window.createTextEditorDecorationType({
        after: {
            color: '#e94560',
            fontStyle: 'italic',
            margin: '0 0 0 1em',
        },
        isWholeLine: false,
    });
    context.subscriptions.push(ceDecorationType);

    // Lean escalation status ghost text. The LSP marks an atom `pending` while
    // it is routed to mumei-lean and `lean_verified` once a sibling proof
    // certificate records the Lean bridge as having discharged it.
    leanDecorationType = vscode.window.createTextEditorDecorationType({
        after: {
            color: '#4f9dde',
            fontStyle: 'italic',
            margin: '0 0 0 1em',
        },
        isWholeLine: false,
    });
    context.subscriptions.push(leanDecorationType);

    verificationDecorationType = vscode.window.createTextEditorDecorationType({
        overviewRulerColor: new vscode.ThemeColor('editorOverviewRuler.infoForeground'),
        overviewRulerLane: vscode.OverviewRulerLane.Left,
    });
    context.subscriptions.push(verificationDecorationType);

    const refreshDecorations = (editor: vscode.TextEditor) => {
        if (editor.document.languageId === 'mumei') {
            updateCounterexampleDecorations(editor);
            updateLeanEscalationDecorations(editor);
            updateVerificationDecorations(editor);
        }
    };
    const refreshAllVisible = () => {
        for (const editor of vscode.window.visibleTextEditors) {
            refreshDecorations(editor);
        }
    };

    context.subscriptions.push(
        vscode.languages.onDidChangeDiagnostics((e) => {
            for (const uri of e.uris) {
                const editor = vscode.window.visibleTextEditors.find(
                    (ed) => ed.document.uri.toString() === uri.toString()
                );
                if (editor) {
                    refreshDecorations(editor);
                }
            }
        })
    );

    context.subscriptions.push(
        vscode.window.onDidChangeActiveTextEditor((editor) => {
            if (editor) {
                refreshDecorations(editor);
            }
        })
    );

    context.subscriptions.push(
        vscode.window.onDidChangeVisibleTextEditors(() => {
            refreshAllVisible();
        })
    );

    refreshAllVisible();
}

function showIntentDrift(uriArg: unknown, atomArg: unknown, scoreArg: unknown) {
    const atom = textOrFallback(atomArg, 'selected atom');
    const score = numericScore(scoreArg);
    const scoreText = score === undefined ? 'unknown' : score.toFixed(2);
    const risk = score === undefined ? 'Unknown' : intentRisk(score);

    showDetailsPanel('mumeiIntentDrift', `Intent Drift: ${atom}`, [
        ['Atom', atom],
        ['Score', scoreText],
        ['Risk', risk],
        ['Document', uriText(uriArg)],
        ['Next step', 'Review requires/ensures clauses against implementation body.'],
    ]);
}

function showSpecCodeMapping(uriArg: unknown, atomArg: unknown, clauseArg: unknown) {
    const atom = textOrFallback(atomArg, 'selected atom');
    const clause = textOrFallback(clauseArg, 'contract');

    showDetailsPanel('mumeiSpecCodeMapping', `Spec-Code Mapping: ${clause}`, [
        ['Atom', atom],
        ['Clause', clause],
        ['Document', uriText(uriArg)],
        ['Mapping', `${clause} clause ↔ ${atom} implementation`],
        ['Next step', 'Inspect diagnostics, counter-examples, and proof artifacts for this atom.'],
    ]);
}

function record(value: unknown): Record<string, unknown> | undefined {
    return value && typeof value === 'object' && !Array.isArray(value)
        ? value as Record<string, unknown>
        : undefined;
}

function verificationData(diag: vscode.Diagnostic): Record<string, unknown> | undefined {
    return record((diag as vscode.Diagnostic & { data?: unknown }).data);
}

function showFailureExplainer(uriArg?: unknown, atomArg?: unknown, dataArg?: unknown) {
    const editor = vscode.window.activeTextEditor;
    const diagnostic = editor && vscode.languages.getDiagnostics(editor.document.uri).find(
        diag => diag.range.start.line === editor.selection.active.line
            && record(verificationData(diag)?.verification_status)
    );
    const data = record(dataArg) ?? (diagnostic && verificationData(diagnostic));
    const status = record(data?.verification_status);
    if (!status) {
        void vscode.window.showInformationMessage('Open a Mumei Verification code lens or select a verification diagnostic.');
        return;
    }

    const atom = textOrFallback(atomArg, 'selected obligation');
    const rows: Array<[string, string]> = [
        ['Atom', atom],
        ['Document', uriText(uriArg)],
        ['Verification', textOrFallback(status.label, 'No verification evidence available')],
    ];
    const triage = record(data?.failure_triage);
    if (triage) {
        rows.push(
            ['Outcome class', textOrFallback(triage.outcome_class, 'Not reported')],
            ['Category', textOrFallback(triage.category, 'Not reported')],
            ['Violated clause', [triage.violated_clause_label, triage.violated_clause]
                .filter(value => typeof value === 'string').join(': ') || 'Not reported'],
        );
        const inputs = record(triage.counterexample_inputs);
        if (inputs && Object.keys(inputs).length > 0) {
            rows.push(['Counterexample inputs', Object.entries(inputs).map(
                ([name, value]) => `${name} = ${typeof value === 'string' ? value : JSON.stringify(value)}`
            ).join('\n')]);
        }
        rows.push(['Likely cause', textOrFallback(triage.likely_cause, 'Not reported')]);
        if (Array.isArray(triage.guidance)) {
            rows.push(['Guidance', triage.guidance.filter(value => typeof value === 'string').join('\n')]);
        }
        if (Array.isArray(triage.next_actions)) {
            rows.push(['Next actions', triage.next_actions.filter(value => typeof value === 'string')
                .map((action, index) => `${index + 1}. ${action}`).join('\n')]);
        }
        if (Array.isArray(triage.repair_candidates)) {
            const repairs = triage.repair_candidates.flatMap(value => {
                const candidate = record(value);
                if (!candidate || typeof candidate.clause !== 'string') {
                    return [];
                }
                if (candidate.weakens_contract === true || candidate.review_only === true) {
                    return [`${candidate.clause} [review-only, weakens contract]`];
                }
                return candidate.validation === 'validated'
                    ? [`${candidate.clause} [validated for this atom; review caller impact]`] : [];
            });
            if (repairs.length > 0) {
                rows.push(['Repair candidates', repairs.join('\n')]);
            }
        }
    }
    showDetailsPanel(
        'mumeiFailureExplainer',
        `${triage ? 'Failure Explainer' : 'Verification Status'}: ${atom}`,
        rows
    );
}

function showDetailsPanel(panelType: string, title: string, rows: Array<[string, string]>) {
    const panel = vscode.window.createWebviewPanel(
        panelType,
        title,
        vscode.ViewColumn.Beside,
        { enableScripts: false }
    );
    const body = rows
        .map(([label, value]) => `<tr><th>${escapeHtml(label)}</th><td>${escapeHtml(value)}</td></tr>`)
        .join('');
    panel.webview.html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<style>
body { font-family: var(--vscode-font-family); padding: 1rem; }
table { border-collapse: collapse; width: 100%; }
th, td { border-bottom: 1px solid var(--vscode-panel-border); padding: 0.5rem; text-align: left; vertical-align: top; }
th { width: 9rem; color: var(--vscode-descriptionForeground); }
td { white-space: pre-wrap; }
</style>
<title>${escapeHtml(title)}</title>
</head>
<body>
<h1>${escapeHtml(title)}</h1>
<table>${body}</table>
</body>
</html>`;
}

function textOrFallback(value: unknown, fallback: string): string {
    return typeof value === 'string' && value.length > 0 ? value : fallback;
}

function numericScore(value: unknown): number | undefined {
    if (typeof value === 'number' && Number.isFinite(value)) {
        return value;
    }
    if (typeof value === 'string') {
        const parsed = Number(value);
        if (Number.isFinite(parsed)) {
            return parsed;
        }
    }
    return undefined;
}

function intentRisk(score: number): string {
    if (score <= 0.30) {
        return 'Low';
    }
    if (score < 0.75) {
        return 'Medium';
    }
    return 'High';
}

function uriText(value: unknown): string {
    if (value instanceof vscode.Uri) {
        return value.toString();
    }
    if (typeof value === 'string' && value.length > 0) {
        return value;
    }
    const editor = vscode.window.activeTextEditor;
    return editor ? editor.document.uri.toString() : 'unknown';
}

function escapeHtml(value: string): string {
    return value
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#39;');
}

function updateCounterexampleDecorations(editor: vscode.TextEditor) {
    if (!ceDecorationType) {
        return;
    }
    const diagnostics = vscode.languages.getDiagnostics(editor.document.uri);
    const decorations: vscode.DecorationOptions[] = [];

    for (const diag of diagnostics) {
        const ceText = extractCounterexampleText(diag);
        if (ceText) {
            decorations.push({
                range: diag.range,
                renderOptions: {
                    after: {
                        contentText: `  // ${ceText}`,
                    },
                },
            });
        }
    }

    editor.setDecorations(ceDecorationType, decorations);
}

function updateLeanEscalationDecorations(editor: vscode.TextEditor) {
    if (!leanDecorationType) {
        return;
    }
    const decorations: vscode.DecorationOptions[] = [];

    for (const diag of vscode.languages.getDiagnostics(editor.document.uri)) {
        const label = extractLeanEscalationText(diag);
        if (label) {
            decorations.push({
                range: diag.range,
                renderOptions: { after: { contentText: `  // ${label}` } },
            });
        }
    }

    editor.setDecorations(leanDecorationType, decorations);
}

function updateVerificationDecorations(editor: vscode.TextEditor) {
    if (!verificationDecorationType) {
        return;
    }
    const decorations = vscode.languages.getDiagnostics(editor.document.uri).flatMap(diag => {
        const data = verificationData(diag);
        const status = record(data?.verification_status);
        const label = status?.label;
        const category = record(data?.failure_triage)?.category;
        return typeof label === 'string' ? [{
            range: diag.range,
            hoverMessage: typeof category === 'string' ? `${label}\n${category}` : label,
        }] : [];
    });
    editor.setDecorations(verificationDecorationType, decorations);
}

function extractLeanEscalationText(diag: vscode.Diagnostic): string | undefined {
    const data: unknown = (diag as unknown as { data?: unknown }).data;
    if (!data || typeof data !== 'object') {
        return undefined;
    }
    const escalation = (data as { lean_escalation?: unknown }).lean_escalation;
    if (!escalation || typeof escalation !== 'object') {
        return undefined;
    }
    const { status, escalation_reason: reason } = escalation as {
        status?: unknown;
        escalation_reason?: unknown;
    };
    if (status === 'lean_verified') {
        return '\u{1F517} lean_verified by mumei-lean';
    }
    if (status === 'stale_translator') {
        return '\u{26A0} stale_translator: lean_verified without current Lean metadata';
    }
    if (status === 'pending') {
        return typeof reason === 'string' && reason.length > 0
            ? `\u{2696} Lean escalation pending (${reason})`
            : '\u{2696} Lean escalation pending';
    }
    return undefined;
}

function extractCounterexampleText(diag: vscode.Diagnostic): string | undefined {
    // Prefer structured `data.counterexample` if the LSP attached one.
    const data: unknown = (diag as unknown as { data?: unknown }).data;
    if (data && typeof data === 'object') {
        const ce = (data as { counterexample?: unknown }).counterexample;
        if (ce && typeof ce === 'object') {
            const parts: string[] = [];
            for (const [k, v] of Object.entries(ce as Record<string, unknown>)) {
                const value = typeof v === 'string' ? v : JSON.stringify(v);
                parts.push(`${k} = ${value}`);
            }
            if (parts.length > 0) {
                return parts.join(', ');
            }
        }
    }
    // Fallback: scrape "Counter-example: …" out of the diagnostic message.
    const match = diag.message.match(/Counter-example:\s*(.+)$/m);
    if (match) {
        return match[1].trim();
    }
    return undefined;
}

export function deactivate(): Thenable<void> | undefined {
    if (!client) {
        return undefined;
    }
    return client.stop();
}
