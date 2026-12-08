"""README hero: a field of dots lit by waves of light (the mark's curve) and by one star.
Run: python3 scripts/readme-art/hero.py <repo root>. Writes assets/readme/hero.svg."""
import math, pathlib, re, sys
root = pathlib.Path(sys.argv[1])
logo = (root / 'assets/brand/final/earendel-logo-night.svg').read_text()
inner = re.search(r'</title>(.*)</svg>', logo, re.S).group(1)
W, H = 1280, 600
NIGHT, ICE, PAPER = '#081321', '#C7E6F3', '#F2F5F7'
STEP = 12          # the grid of dots
P = 640            # one wave length; the ribbons slide by exactly this, so the loop has no seam
SX, SY = 1036, 150 # the star

def ribbon(y0, amp, phase):
    """A sine ribbon three periods wide, as cubic segments."""
    d, x = '', -P
    n = 12 * 3
    for k in range(n + 1):
        px = -P + k * (3 * P / n)
        py = y0 + amp * math.sin(2 * math.pi * (px / P) + phase)
        d += ('M' if k == 0 else 'L') + f'{px:.0f} {py:.1f} '
    return d

o = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" aria-labelledby="t d">',
     '<title id="t">Earendel</title><desc id="d">The Earendel mark over a field of dots. Waves of light cross the field and one star shines in it.</desc>',
     f'''<defs>
<pattern id="dots" width="{STEP}" height="{STEP}" patternUnits="userSpaceOnUse"><circle cx="{STEP/2}" cy="{STEP/2}" r="2.4" fill="#fff"/></pattern>
<pattern id="fine" width="{STEP}" height="{STEP}" patternUnits="userSpaceOnUse"><circle cx="{STEP/2}" cy="{STEP/2}" r="1" fill="{ICE}"/></pattern>
<mask id="m"><rect width="{W}" height="{H}" fill="url(#dots)"/></mask>
<filter id="soft" x="-20%" y="-60%" width="140%" height="220%"><feGaussianBlur stdDeviation="2.5"/></filter>
<filter id="softer" x="-20%" y="-60%" width="140%" height="220%"><feGaussianBlur stdDeviation="16"/></filter>
<radialGradient id="star" cx="50%" cy="50%" r="50%"><stop offset="0" stop-color="#fff"/><stop offset=".18" stop-color="{PAPER}" stop-opacity=".95"/><stop offset=".5" stop-color="{ICE}" stop-opacity=".45"/><stop offset="1" stop-color="{ICE}" stop-opacity="0"/></radialGradient>
<linearGradient id="left" x1="0" x2="1"><stop offset="0" stop-color="{NIGHT}" stop-opacity=".92"/><stop offset=".42" stop-color="{NIGHT}" stop-opacity=".5"/><stop offset=".6" stop-color="{NIGHT}" stop-opacity="0"/></linearGradient>
<clipPath id="r"><rect width="{W}" height="{H}" rx="18"/></clipPath>
</defs>''',
     f'<g clip-path="url(#r)"><rect width="{W}" height="{H}" fill="{NIGHT}"/>',
     f'<rect width="{W}" height="{H}" fill="url(#fine)" opacity=".10"/>',
     '<g mask="url(#m)">']
for y0, amp, ph, sw, op, dur, f, col in [(468, 54, 0.0, 30, 1, 26, 'soft', PAPER), (500, 48, 0.55, 18, .8, 26, 'soft', ICE), (528, 42, 1.1, 10, .6, 26, 'soft', ICE), (436, 60, -0.55, 12, .5, 26, 'soft', ICE), (410, 66, -1.1, 6, .32, 26, 'soft', ICE), (480, 60, 0.3, 190, .22, 41, 'softer', '#5fb3dc')]:
    o.append(f'<g filter="url(#{f})" opacity="{op}"><path d="{ribbon(y0, amp, ph)}" fill="none" stroke="{col}" stroke-width="{sw}" stroke-linecap="round"><animateTransform attributeName="transform" type="translate" from="0 0" to="{P} 0" dur="{dur}s" repeatCount="indefinite"/></path></g>')
o.append(f'<circle cx="{SX}" cy="{SY}" r="210" fill="url(#star)"><animate attributeName="r" values="180;236;180" dur="8s" repeatCount="indefinite"/></circle>')
# four rays of the star, drawn in dots too
for ang in (0, 90):
    o.append(f'<g transform="translate({SX} {SY}) rotate({ang})"><ellipse rx="190" ry="7" fill="{PAPER}" filter="url(#soft)" opacity=".85"><animate attributeName="rx" values="150;230;150" dur="8s" repeatCount="indefinite"/></ellipse></g>')
o.append('</g>')
o.append(f'<circle cx="{SX}" cy="{SY}" r="5" fill="#fff"/>')
o.append(f'<rect width="{W}" height="380" fill="url(#left)"/>')
o.append(f'<g transform="translate(76 76) scale(.5)">{inner}</g>')
font = "font-family=\"-apple-system,BlinkMacSystemFont,'SF Pro Display','Segoe UI',Helvetica,Arial,sans-serif\""
mono = "font-family=\"ui-monospace,'SF Mono',SFMono-Regular,Menlo,Consolas,monospace\""
o.append(f'<text x="100" y="312" {font} font-size="32" fill="{PAPER}">An agent harness for your Mac.</text>')
o.append(f'<text x="100" y="354" {font} font-size="32" fill="{ICE}">The models run here.</text>')
o.append(f'<text x="100" y="398" {mono} font-size="13" letter-spacing="2" fill="{ICE}" opacity=".7">LOCAL  ·  OPEN WEIGHTS  ·  WORKS WITHOUT A NETWORK  ·  AGPL-3.0</text>')
o.append('</g></svg>')
(root / 'assets/readme/hero.svg').write_text('\n'.join(o))
