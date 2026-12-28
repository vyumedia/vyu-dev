export function rotatedSize(width: number, height: number, degrees: number) {
  const angle = Math.abs(degrees % 180);
  if (angle === 0) return { width, height };
  if (angle === 90) return { width: height, height: width };
  const radians = (angle * Math.PI) / 180;
  const c = Math.abs(Math.cos(radians));
  const s = Math.abs(Math.sin(radians));
  return { width: width * c + height * s, height: width * s + height * c };
}
