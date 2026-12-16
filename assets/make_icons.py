"""앱 아이콘(A 이젤)을 만든다. 명령줄 도구는 같은 그림에 >_ 표시를 더한다.

좌표는 256 기준이며 4배로 그린 뒤 줄인다. 16~24px은 선을 굵게 한 전용 그림을 쓴다.
실행: python make_icons.py   (Pillow 필요)
"""
import os

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
BACK, WOOD, CANVAS = "#2f3a66", "#d9a86c", "#fbf6ea"
HILL, SUN = "#4f8f7b", "#f2a541"
BADGE, INK = "#111318", "#7ee2a8"
K = 4  # 확대 배율


def xy(*values):
    return [v * K for v in values]


def stroke(draw, points, width, color):
    """끝과 꺾이는 곳이 둥근 선."""
    scaled = [(x * K, y * K) for x, y in points]
    draw.line(scaled, fill=color, width=width * K, joint="curve")
    radius = width * K / 2
    for x, y in scaled:
        draw.ellipse([x - radius, y - radius, x + radius, y + radius], fill=color)


def easel(small):
    image = Image.new("RGBA", (256 * K, 256 * K), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    draw.rounded_rectangle(xy(0, 0, 255.75, 255.75), radius=56 * K, fill=BACK)
    if small:
        for line in ([(78, 164), (50, 228)], [(178, 164), (206, 228)]):
            stroke(draw, line, 30, WOOD)
        draw.rounded_rectangle(xy(28, 30, 228, 174), radius=14 * K, fill=CANVAS)
        draw.polygon([(x * K, y * K) for x, y in [(44, 156), (102, 86), (140, 126), (160, 108), (212, 156)]], fill=HILL)
        draw.ellipse(xy(152, 46, 204, 98), fill=SUN)
    else:
        for line in ([(84, 168), (62, 226)], [(172, 168), (194, 226)], [(128, 168), (128, 214)]):
            stroke(draw, line, 16, WOOD)
        draw.rounded_rectangle(xy(48, 46, 208, 170), radius=12 * K, fill=CANVAS)
        draw.polygon([(x * K, y * K) for x, y in [(62, 154), (106, 102), (134, 134), (154, 114), (194, 154)]], fill=HILL)
        draw.ellipse(xy(146, 66, 182, 102), fill=SUN)
    return image


def with_badge(image, small):
    draw = ImageDraw.Draw(image)
    if small:
        draw.rounded_rectangle(xy(72, 112, 254, 254), radius=24 * K, fill=BADGE, outline="white", width=12 * K)
        stroke(draw, [(106, 148), (142, 182), (106, 216)], 24, INK)
        stroke(draw, [(166, 218), (218, 218)], 24, INK)
    else:
        draw.rounded_rectangle(xy(108, 132, 252, 244), radius=20 * K, fill=BADGE, outline="white", width=8 * K)
        stroke(draw, [(138, 164), (166, 188), (138, 212)], 15, INK)
        stroke(draw, [(180, 214), (220, 214)], 15, INK)
    return image


def render(size, cli):
    small = size <= 24
    image = easel(small)
    if cli:
        image = with_badge(image, small)
    return image.resize((size, size), Image.LANCZOS)


SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
for name, cli in [("app", False), ("cli", True)]:
    frames = [render(size, cli) for size in SIZES]
    frames[-1].save(os.path.join(HERE, f"{name}.ico"), format="ICO",
                    sizes=[(s, s) for s in SIZES], append_images=frames[:-1])
    for size in (32, 256):
        render(size, cli).save(os.path.join(HERE, f"{name}-{size}.png"))

# 확인용 모음 그림
sheet = Image.new("RGBA", (760, 330), "#d8d8d8")
for row, cli in enumerate([False, True]):
    x = 12
    for size in [256, 128, 64, 48, 32, 24, 20, 16]:
        shown = render(size, cli)
        if row == 0:
            sheet.alpha_composite(shown.resize((150, 150)) if size == 256 else shown, (x, 10))
        else:
            sheet.alpha_composite(shown.resize((150, 150)) if size == 256 else shown, (x, 170))
        x += (150 if size == 256 else size) + 18
sheet.save(os.path.join(HERE, "preview.png"))
print("아이콘 생성 완료")
