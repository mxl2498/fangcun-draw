const TraceDrawPlugin = {
  name: 'grid-layout', version: '1.0.0',
  run() {
    const originals = ActiveSelection.Shapes;
    if (!originals.length) return print('Select objects first.');
    const input = prompt('Columns, rows, horizontal pitch mm, vertical pitch mm', '');
    if (!input) return;
    const values = input.split(',').map(Number);
    const [cols, rows, dx, dy] = values;
    if (values.length !== 4 || ![cols, rows].every(n => Number.isInteger(n) && n >= 1 && n <= 100)
        || ![dx, dy].every(n => n > 0 && n <= 10000)
        || (cols * rows - 1) * originals.length > 500)
      return print('Use 1-100 rows/columns, positive pitch up to 10000 mm and at most 500 copies.');
    for (let y = 0; y < rows; y++)
      for (let x = 0; x < cols; x++)
        if (x || y) originals.forEach(shape => shape.Duplicate(x * dx, y * dy));
  }
};
