"""Names the wheel after the system its hub runs on. Everything else is in pyproject.toml."""
import os

from setuptools import setup
from setuptools.command.bdist_wheel import bdist_wheel


class Wheel(bdist_wheel):
    def get_tag(self):
        system = os.environ.get("MOTIONSTAGE_WHEEL")
        return ("py3", "none", system) if system else super().get_tag()


setup(cmdclass={"bdist_wheel": Wheel})
