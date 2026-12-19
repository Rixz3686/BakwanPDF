export function defaultBakwanFileName(ext: string, now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const yyyy = now.getFullYear();
  const mm = pad(now.getMonth() + 1);
  const dd = pad(now.getDate());
  const hh = pad(now.getHours());
  const min = pad(now.getMinutes());
  const ss = pad(now.getSeconds());
  const cleanExt = ext.replace(/^\.+/, "");
  return `BakwanPDF_${yyyy}-${mm}-${dd}_${hh}-${min}-${ss}.${cleanExt}`;
}
