export const TRAFFIC_SLOTS = 45;

const KIB = 1024;
const NICE_STEPS = [0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000].map((step) => step * KIB);

export function niceCeiling(peak: number): number {
  const padded = Math.max(0.1 * KIB, peak * 1.25);
  for (const step of NICE_STEPS) {
    if (padded <= step) return step;
  }
  return Math.ceil(padded / (100 * KIB)) * 100 * KIB;
}

export function trafficTicks(max: number): number[] {
  return [max, max / 2, 0];
}

