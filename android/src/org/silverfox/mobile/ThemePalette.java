package org.silverfox.mobile;

/**
 * Silverfox light and dark palettes (from app/src/kit.rs),
 * tuned for WCAG AA contrast and visual restraint so the photo remains
 * the brightest, most colourful thing on screen.
 */
public final class ThemePalette {
    public final boolean dark;
    public final int body;
    public final int lift;
    public final int pit;
    public final int ink;
    public final int sub;
    public final int mark;
    public final int markInk;
    public final int line;
    public final int keyBg;
    public final int keyInk;
    public final int pillBg;
    public final int pressedBg;
    public final int focusRing;
    public final int errorBg;
    public final int errorInk;
    public final int badgeEstBg;
    public final int badgeEstInk;

    private ThemePalette(
            boolean dark,
            int body,
            int lift,
            int pit,
            int ink,
            int sub,
            int mark,
            int markInk,
            int line,
            int keyBg,
            int keyInk,
            int pillBg,
            int pressedBg,
            int focusRing,
            int errorBg,
            int errorInk,
            int badgeEstBg,
            int badgeEstInk
    ) {
        this.dark = dark;
        this.body = body;
        this.lift = lift;
        this.pit = pit;
        this.ink = ink;
        this.sub = sub;
        this.mark = mark;
        this.markInk = markInk;
        this.line = line;
        this.keyBg = keyBg;
        this.keyInk = keyInk;
        this.pillBg = pillBg;
        this.pressedBg = pressedBg;
        this.focusRing = focusRing;
        this.errorBg = errorBg;
        this.errorInk = errorInk;
        this.badgeEstBg = badgeEstBg;
        this.badgeEstInk = badgeEstInk;
    }

    public static final ThemePalette SILVER = new ThemePalette(
            false,
            0xFFDFE1E5,
            0xFFE9EBEE,
            0xFFCDD0D6,
            0xFF23252A,
            0xFF4C5058,
            0xFFDD4A07,
            0xFFA43502,
            0x33262C3A,
            0xFF2B2E33,
            0xFFF5F6F8,
            0xFFFBFBFC,
            0xFFD2D5DC,
            0xFF1A1C20,
            0xFFF5E3E0,
            0xFF8C1D18,
            0xFFD5D8DF,
            0xFF434750
    );

    public static final ThemePalette DARK = new ThemePalette(
            true,
            0xFF2B2D31,
            0xFF33363B,
            0xFF202226,
            0xFFEEF0F2,
            0xFFB2B6BF,
            0xFFFF7A33,
            0xFFFF9A62,
            0x80000000,
            0xFFE8EAEE,
            0xFF1D1F23,
            0xFF474B52,
            0xFF3E4249,
            0xFFF5F6F8,
            0xFF472725,
            0xFFFFB4AB,
            0xFF3E424A,
            0xFFD0D4DC
    );

    public static ThemePalette of(boolean dark) {
        return dark ? DARK : SILVER;
    }
}
