/**
 * A pattern that looks back (`(?<!…)`). Safari understands them since 16.4. Before that one finds nothing here, where a
 * literal in the code would keep the whole app from starting.
 */
export function pattern(source: string, flags = ''): RegExp {
  try {
    return new RegExp(source, flags);
  } catch {
    return new RegExp('(?!)', flags);
  }
}
