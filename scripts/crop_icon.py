from PIL import Image

src = r"C:/dev/Phoenix/Phoenix.png"
out = r"C:/dev/Phoenix/Phoenix_cropped.png"

img = Image.open(src).convert("RGBA")
alpha = img.split()[3]

# Ігноруємо напівпрозору тінь: рахуємо bbox лише по щільно непрозорих пікселях
solid = alpha.point(lambda a: 255 if a >= 200 else 0)
bbox = solid.getbbox()
print("solid bbox", bbox, "->", (bbox[2] - bbox[0], bbox[3] - bbox[1]))

cropped = img.crop(bbox)
# розтягуємо обрізаний квадрат рівно в 1024×1024 (заповнює кадр без полів)
canvas = cropped.resize((1024, 1024), Image.LANCZOS)
canvas.save(out)
print("saved", canvas.size)
