"""UE のマテリアルを一覧から選んで、同名のシェーダーを作るウィンドウ（Maya 2025 以降、PySide6）。

maya_import_materials.py をドロップしてできるシェルフのボタンから開く。使い方は README.md を参照。
"""
import importlib
import re

import maya_import_materials as materials
from maya import cmds
from maya import OpenMayaUI
from PySide6 import QtCore, QtGui, QtWidgets
from shiboken6 import wrapInstance

importlib.reload(materials)

WINDOW_NAME = "cliothecaUeMaterialWindow"
ALL = "すべて"
COLUMNS = ("マテリアル", "Maya", "BaseColor", "UE のフォルダ")
COLORS = {materials.INVALID: "#e06c60", materials.CONFLICT: "#e06c60", materials.NO_FILE: "#d9b45b",
          materials.NO_TEXTURE: "#8c8c8c", materials.IN_SCENE: "#7fb87f"}


# Maya の配色だとチェックボックスが背景に溶けて見えないので、枠と色を付ける
CHECKBOX_STYLE = """
QTreeView::indicator { width: 11px; height: 11px; border: 1px solid #9a9a9a; border-radius: 2px; background: #2b2b2b; }
QTreeView::indicator:hover { border-color: #ffffff; }
QTreeView::indicator:checked { background: #5aa9dd; border-color: #a9d6f2; }
"""


def name_matches(text, name):
    """カンマで区切った条件のどれかに合うか。1 つの条件の中の空白区切りは、すべて含むもの。"""
    groups = [words for words in (part.split() for part in re.split("[,，、]", text.lower())) if words]
    return not groups or any(all(word in name.lower() for word in words) for words in groups)


def folder_of(entry):
    return entry["ue_path"].rsplit("/", 1)[0]


class MaterialWindow(QtWidgets.QDialog):
    def __init__(self, parent=None):
        super().__init__(parent)
        self.setObjectName(WINDOW_NAME)
        self.setWindowTitle("UE マテリアル")
        self.setAttribute(QtCore.Qt.WA_DeleteOnClose)
        self.resize(860, 560)

        self.path_label = QtWidgets.QLabel()
        self.path_label.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        reload_button = QtWidgets.QPushButton("読み直す", clicked=self.reload)
        choose_button = QtWidgets.QPushButton("JSON を選ぶ...", clicked=self.choose)

        self.name_filter = QtWidgets.QLineEdit(placeholderText="名前で絞り込む（例：Bld, Prop wood　カンマ＝どれか、空白＝すべて含む）")
        self.name_filter.setClearButtonEnabled(True)
        self.folder_filter = QtWidgets.QComboBox()
        self.folder_filter.setSizeAdjustPolicy(QtWidgets.QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.color_filter = QtWidgets.QComboBox()
        self.color_filter.addItems([ALL, materials.HAS_FILE, materials.SOLID, materials.NO_FILE, materials.NO_TEXTURE])
        self.scene_filter = QtWidgets.QComboBox()
        self.scene_filter.addItems([ALL, materials.NOT_IN_SCENE, materials.IN_SCENE])
        self.name_filter.textChanged.connect(self.apply_filter)
        for box in (self.folder_filter, self.color_filter, self.scene_filter):
            box.currentIndexChanged.connect(self.apply_filter)

        self.tree = QtWidgets.QTreeWidget()
        self.tree.setHeaderLabels(COLUMNS)
        self.tree.setStyleSheet(CHECKBOX_STYLE)
        self.tree.setRootIsDecorated(False)
        self.tree.setUniformRowHeights(True)
        self.tree.setSortingEnabled(True)
        self.tree.sortByColumn(0, QtCore.Qt.AscendingOrder)
        self.tree.setSelectionMode(QtWidgets.QAbstractItemView.ExtendedSelection)
        for column, width in enumerate((250, 90, 150)):
            self.tree.setColumnWidth(column, width)
        self.tree.itemChanged.connect(self.on_item_changed)

        check_button = QtWidgets.QPushButton("表示中をチェック", clicked=lambda: self.check_visible(True))
        uncheck_button = QtWidgets.QPushButton("チェックをすべて外す", clicked=self.uncheck_all)
        self.count_label = QtWidgets.QLabel()
        self.checked_button = QtWidgets.QPushButton(clicked=lambda: self.create(self.checked()))
        self.visible_button = QtWidgets.QPushButton(clicked=lambda: self.create(self.visible()))

        layout = QtWidgets.QVBoxLayout(self)
        layout.addLayout(self.row(self.path_label, None, reload_button, choose_button))
        layout.addWidget(self.name_filter)
        layout.addLayout(self.row(QtWidgets.QLabel("フォルダ"), self.folder_filter, QtWidgets.QLabel("BaseColor"),
                                  self.color_filter, QtWidgets.QLabel("Maya"), self.scene_filter, stretch=1))
        layout.addWidget(self.tree)
        layout.addLayout(self.row(check_button, uncheck_button, None, self.count_label))
        layout.addLayout(self.row(self.checked_button, self.visible_button))
        for button in self.findChildren(QtWidgets.QPushButton):
            button.setAutoDefault(False)  # 絞り込みの欄で Enter を押しても、何も実行しない
        self.load(materials.last_path())

    @staticmethod
    def row(*widgets, stretch=None):
        layout = QtWidgets.QHBoxLayout()
        for i, widget in enumerate(widgets):
            if widget is None:
                layout.addStretch()
            else:
                layout.addWidget(widget, int(i == stretch))
        return layout

    # --- 読み込み ---
    def choose(self):
        path = materials.ask_path()
        if path:
            self.load(path)

    def reload(self):
        self.load(materials.last_path())

    def load(self, path):
        checked = {i.data(0, QtCore.Qt.UserRole)["ue_path"] for i in self.checked()}
        folder = self.folder_filter.currentText()
        entries, message = [], "「JSON を選ぶ...」から、UE から書き出した JSON を選んでください"
        if path:
            try:
                entries, message = materials.load_entries(path), path
            except (OSError, ValueError, KeyError, RuntimeError) as e:
                message = "読み込めませんでした: {}（{}）".format(path, e)
                cmds.warning(message)
        self.path_label.setText(message)

        self.tree.blockSignals(True)
        self.tree.setSortingEnabled(False)
        self.tree.clear()
        for entry in entries:
            item = QtWidgets.QTreeWidgetItem([entry["name"], "", materials.base_color_state(entry), folder_of(entry)])
            item.setData(0, QtCore.Qt.UserRole, entry)
            item.setToolTip(2, entry["file"] or entry["texture"] or "")
            item.setCheckState(0, QtCore.Qt.Checked if entry["ue_path"] in checked else QtCore.Qt.Unchecked)
            self.tree.addTopLevelItem(item)
        self.tree.setSortingEnabled(True)
        self.tree.blockSignals(False)

        # フォルダの条件は「その下の階層もすべて」。途中の階層も選べるようにする
        folders = set()
        for entry in entries:
            parts = folder_of(entry).split("/")
            folders.update("/".join(parts[:n]) for n in range(2, len(parts) + 1))
        self.folder_filter.blockSignals(True)
        self.folder_filter.clear()
        self.folder_filter.addItems([ALL] + sorted(folders, key=str.lower))
        self.folder_filter.setCurrentIndex(max(0, self.folder_filter.findText(folder)))
        self.folder_filter.blockSignals(False)
        self.refresh_scene()

    def refresh_scene(self):
        """Maya のシーンにあるかどうかを調べ直す。"""
        self.tree.blockSignals(True)
        self.tree.setSortingEnabled(False)
        for item in self.items():
            state = materials.scene_state(item.data(0, QtCore.Qt.UserRole)["name"])
            item.setText(1, state)
            for column in (1, 2):
                color = COLORS.get(item.text(column))
                item.setForeground(column, QtGui.QBrush(QtGui.QColor(color)) if color else QtGui.QBrush())
            usable = state in (materials.IN_SCENE, materials.NOT_IN_SCENE)
            flags = item.flags()
            item.setFlags(flags | QtCore.Qt.ItemIsUserCheckable if usable else flags & ~QtCore.Qt.ItemIsUserCheckable)
            if not usable:
                item.setData(0, QtCore.Qt.CheckStateRole, None)  # チェックボックス自体を出さない
            elif item.data(0, QtCore.Qt.CheckStateRole) is None:
                item.setCheckState(0, QtCore.Qt.Unchecked)
        self.tree.setSortingEnabled(True)
        self.tree.blockSignals(False)
        self.apply_filter()

    def event(self, event):
        # シーンを開き直したり、シェーダーを消したりしたあとに戻ってきたとき
        if event.type() == QtCore.QEvent.WindowActivate and hasattr(self, "visible_button"):
            self.refresh_scene()
        return super().event(event)

    # --- 絞り込みとチェック ---
    def items(self):
        return [self.tree.topLevelItem(i) for i in range(self.tree.topLevelItemCount())]

    @staticmethod
    def usable(item):
        return bool(item.flags() & QtCore.Qt.ItemIsUserCheckable)

    def visible(self):
        return [i for i in self.items() if not i.isHidden() and self.usable(i)]

    def checked(self):
        return [i for i in self.items() if i.checkState(0) == QtCore.Qt.Checked]

    def matches(self, item):
        folder = self.folder_filter.currentText()
        return (name_matches(self.name_filter.text(), item.text(0))
                and (folder == ALL or (item.text(3) + "/").startswith(folder + "/"))
                and self.color_filter.currentText() in (ALL, item.text(2))
                and self.scene_filter.currentText() in (ALL, item.text(1)))

    def apply_filter(self, *_):
        for item in self.items():
            item.setHidden(not self.matches(item))
        self.update_counts()

    def update_counts(self):
        items = self.items()
        shown = sum(not i.isHidden() for i in items)
        checked, visible = len(self.checked()), len(self.visible())
        self.count_label.setText("{} 個中 {} 個を表示".format(len(items), shown))
        self.checked_button.setText("チェックした {} 個を生成・更新".format(checked))
        self.checked_button.setEnabled(checked > 0)
        self.visible_button.setText("条件に合う {} 個を生成・更新".format(visible))
        self.visible_button.setEnabled(visible > 0)

    def on_item_changed(self, item, column):
        """選択中の行のチェックを変えたら、選択しているほかの行もそろえる。"""
        if column != 0:
            return
        if item.isSelected():
            self.set_checked([i for i in self.tree.selectedItems() if not i.isHidden()], item.checkState(0))
        self.update_counts()

    def set_checked(self, items, state):
        self.tree.blockSignals(True)
        for item in items:
            if self.usable(item):
                item.setCheckState(0, state)
        self.tree.blockSignals(False)
        self.tree.viewport().update()
        self.update_counts()

    def check_visible(self, _=True):
        self.set_checked(self.visible(), QtCore.Qt.Checked)

    def uncheck_all(self):
        self.set_checked(self.items(), QtCore.Qt.Unchecked)

    # --- 生成 ---
    def create(self, items):
        materials.report(materials.import_entries([i.data(0, QtCore.Qt.UserRole) for i in items]))
        self.refresh_scene()


def maya_main_window():
    pointer = OpenMayaUI.MQtUtil.mainWindow()
    return wrapInstance(int(pointer), QtWidgets.QWidget) if pointer else None


def show():
    """ウィンドウを開く。すでに開いていれば開き直す。"""
    for widget in QtWidgets.QApplication.topLevelWidgets():
        if widget.objectName() == WINDOW_NAME:
            widget.close()
    window = MaterialWindow(maya_main_window())
    window.show()
    return window
