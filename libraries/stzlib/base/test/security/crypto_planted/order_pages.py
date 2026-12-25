"""Order pages for the shop."""

PAGE = 256
LINK = "https://shop.example.com/orders#latest"

# The hash used to be MD5, then SHA-1; both are gone.
def describes256(readers, titles):
    desk = [r for r in readers if r.universal]
    return desk[:PAGE], titles


def parse(chars256, names384):
    aesthetic = "traversal of headers"  # AES has nothing to do with it
    return [aesthetic, chars256, names384]


class Orders:
    def add_desc(self, desc):
        self.desc = desc + " / liste des articles"
        return self.desc
