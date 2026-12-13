"""Guard against the ICU dependency collision seen in the shipped EXE."""
from pathlib import Path
import sys

from PyInstaller.archive.readers import CArchiveReader


def check(path, runtime=None):
    archive = CArchiveReader(str(path))
    files = set(archive.toc)
    if runtime is not None:
        if not (runtime / "PySide6/Qt6Widgets.dll").is_file():
            raise RuntimeError("安装目录缺少 Qt Widgets 运行库。")
        files.update(str(p.relative_to(runtime)) for p in runtime.rglob("*") if p.is_file())
    normalized = {name.replace("\\", "/") for name in files}
    # This pinned Qt Windows build uses the Windows ICU API, not a tool's ICU.
    collisions = [name for name in files
                  if Path(name).name.casefold() in ("icuuc.dll", "icuin.dll", "icudt.dll")]
    if collisions:
        raise RuntimeError(f"打包混入了可能与 Windows ICU 冲突的 DLL：{collisions}")
    if "valorant_toxic_tamer/update_install.ps1" not in normalized:
        raise RuntimeError("打包缺少启动安装向导所需的 update_install.ps1。")
    if "valorant_toxic_tamer/assets/app.ico" not in normalized:
        raise RuntimeError("打包缺少窗口和系统托盘所需的 app.ico。")
    modules = archive.open_embedded_archive("PYZ.pyz").toc
    ui_modules = {f"valorant_toxic_tamer.{name}" for name in
                  ("ui", "ui_management", "ui_settings", "ui_categories", "ui_import", "ui_widgets",
                   "category_wheel", "wheel_settings", "ui_mcp", "mcp_stdio", "mcp_service",
                   "mcp_wire", "mcp_tools", "mcp_control")}
    if not ui_modules.issubset(modules):
        raise RuntimeError("打包缺少界面页面、对话框或列表绘制模块。")
    if "valorant_toxic_tamer.elevation" not in modules:
        raise RuntimeError("打包缺少启动时请求管理员权限所需的 elevation 模块。")
    if "valorant_toxic_tamer.data_migration" not in modules:
        raise RuntimeError("打包缺少个人数据迁移模块。")
    if not {"valorant_toxic_tamer.entrypoint", "valorant_toxic_tamer.update_process",
            "valorant_toxic_tamer.update_protocol", "valorant_toxic_tamer.update_manifest",
            "valorant_toxic_tamer.update_settings", "valorant_toxic_tamer.updater",
            "valorant_toxic_tamer.import_process", "valorant_toxic_tamer.update_files"}.issubset(modules):
        raise RuntimeError("打包缺少独立检查更新进程所需的模块。")
    if not {"truststore", "truststore._api", "truststore._windows"}.issubset(modules):
        raise RuntimeError("打包缺少 Windows 原生 HTTPS 证书验证所需的 truststore。")
    print(f"打包依赖检查通过：{path}")


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
