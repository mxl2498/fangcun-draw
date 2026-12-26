const TraceDrawPlugin = {
  name: 'batch-export', version: '1.0.0',
  run() {
    const base = prompt('Absolute local path without extension, e.g. /tmp/sample', '');
    if (!base) return;
    const absolute = /^\/(?!\/)/.test(base) || /^[A-Za-z]:[\\/]/.test(base);
    const parts = base.replace(/^[A-Za-z]:/, '').split(/[\\/]/).slice(1);
    if (!absolute || (base.startsWith('/') && base.includes('\\'))
        || parts.some(p => !p || /[\x00-\x1f:]/.test(p) || /[. ]$/.test(p)))
      return print('Use a local absolute path and file stem.');
    const files = [base + '.svg', base + '.pdf'];
    if (prompt('Write current page SVG and whole document PDF? Existing files will be replaced. Type EXPORT to confirm: ' + files.join(', '), '') !== 'EXPORT') return;
    for (const file of files) {
      try { ActiveDocument.Export(file); }
      catch (e) { return print('Stopped at ' + file + '. Check earlier outputs before retrying. ' + e); }
      print('Written: ' + file);
    }
  }
};
