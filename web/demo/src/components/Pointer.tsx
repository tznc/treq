import { interpolate } from "remotion";
import { C } from "../theme.ts";

/**
 * The recorded pointer, drawn at window pixels inside the camera, so it
 * grows with the zoom (less than the window does). A click sends a ring out.
 */
export function Pointer({ x, y, scale, clickAge }: { x: number; y: number; scale: number; clickAge: number | null }) {
  const size = 26 / Math.sqrt(scale);
  return (
    <>
      {clickAge === null ? null : (
        <div
          style={{
            position: "absolute",
            left: x,
            top: y,
            width: 0,
            height: 0,
            borderRadius: "50%",
            boxShadow: `0 0 0 ${interpolate(clickAge, [0, 0.6], [4, 30])}px ${C.blue}`,
            opacity: interpolate(clickAge, [0, 0.6], [0.7, 0]),
          }}
        />
      )}
      <svg
        viewBox="0 0 24 24"
        width={size}
        height={size}
        style={{
          position: "absolute",
          left: x - size * 0.2,
          top: y - size * 0.1,
          transform: `scale(${clickAge !== null && clickAge < 0.12 ? 0.85 : 1})`,
          filter: "drop-shadow(0 2px 3px rgba(0,0,0,0.45))",
        }}
      >
        <path d="M5 2.5v17.2l4.3-4.1 2.8 6.4 3-1.3-2.8-6.3h6.1z" fill="#111" stroke="#fff" strokeWidth="1.5" strokeLinejoin="round" />
      </svg>
    </>
  );
}
