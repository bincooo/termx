# vendor/patches/

这里存放 `vendor/` 各本地副本相对上游 crates.io 发布包的补丁，均可用
`patch -p1`（在解包后的 crate 根目录）套用。补丁以对应版本的原始 `.crate` 为
基准；升级依赖时取新版本的 `.crate`，套用旧补丁、解决冲突后再覆盖回 `vendor/`。

| 补丁 | 上游包 | 基准版本 | 覆盖文件 | 内容 |
| --- | --- | --- | --- | --- |
| `gpui-pre-linux-0.3.16.patch` | `gpui-pre-linux` | 0.3.16 | `Cargo.toml`、`src/` | X11 SHAPE 输入区域裁剪（`Cargo.toml` 为 `x11rb` 打开 `shape` feature）、窗口四角按光标主题解析 `top_left_corner` 等专用角光标（X11），以及 X11 XIM/fcitx5 输入法自动重连与 IC 复用 |

补丁均已用 `patch -p1` 在对应版本的原始 `.crate` 上验证，应用后的 `src/`
（以及 `gpui-pre-linux` 的 `Cargo.toml`）与 `vendor/` 中的副本逐字节一致。
也可以用 `git apply -p1` 套用，但要在解包目录（且不位于其它 git 工作树内）执行，
否则 `git apply` 会按外层仓库根解析路径。

## 升级步骤

以 `gpui-pre-linux` 为例（其余同理）：

```sh
name=gpui-pre-linux
old=0.3.16
new=<新版本>
tmp=$(mktemp -d)
curl -fsSL -o "$tmp/$name-$new.crate" \
  "https://static.crates.io/crates/$name/$name-$new.crate"
mkdir -p "$tmp/src"
tar xzf "$tmp/$name-$new.crate" -C "$tmp/src" --strip-components=1
cd "$tmp/src"

# 先 dry-run 看冲突，再实际应用；冲突处手工合并
patch -p1 --dry-run < /path/to/vendor/patches/$name-$old.patch
patch -p1 < /path/to/vendor/patches/$name-$old.patch
```

合并完成后，将结果覆盖到 `vendor/<目录>/`，并基于新版本重新生成补丁文件
（例如 `gpui-pre-linux-$new.patch`，旧版本补丁即可删除）：

```sh
# 在项目根目录：a/ 放上游解包内容，b/ 放处理后的 vendor 副本，只比对需要的路径
git diff --no-index --no-prefix a b > vendor/patches/gpui-pre-linux-$new.patch
```

其中 `a/`、`b/` 只放入需要比对的 `Cargo.toml` 和 `src/`（见下方约定）。

## 补丁之外的上游差异

为缩减体积，`vendor/` 中的副本还删除了发布包里的 `Cargo.toml.orig`、
`Cargo.lock`、`tests/`、`examples/`、`benches/`，并相应删除了 `Cargo.toml` 中的
`[[test]]` / `[[example]]` / `[[bench]]` 条目。这些只是打包习惯，不属于代码补丁；
重新解包上游后保留它们不影响构建，因此未写入补丁。

## 回归验证

```sh
# 逐个检查补丁能否干净套用到对应版本的原始 crate 上
for p in vendor/patches/*.patch; do
  patch -p1 --dry-run -d /path/to/unpacked-crate < "$p"
done
```
