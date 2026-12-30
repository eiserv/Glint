# Changelog

## [0.3.1](https://github.com/eiserv/Glint/compare/v0.3.0...v0.3.1) (2026-12-30)


### Bug Fixes

* **engine:** recognize borderless games without a confined pointer ([11e73fa](https://github.com/eiserv/Glint/commit/11e73faec38deda14522256905fbc5de061ea2a3))
* **engine:** recognize borderless games without a confined pointer ([9dd6e28](https://github.com/eiserv/Glint/commit/9dd6e2849b97f7221afed59033c93e2f429e379f))


### Performance Improvements

* **caret:** stop asking for a caret while only the mouse moves ([dce91b2](https://github.com/eiserv/Glint/commit/dce91b277efcec6b446463a9bd0332fe146c03ca))
* draw on the GPU of the main display and leave games alone ([1b8d848](https://github.com/eiserv/Glint/commit/1b8d848b18f717383e6df52ff0e6472eac7fc2df))
* **engine:** draw on the GPU of the main display ([33a1851](https://github.com/eiserv/Glint/commit/33a1851f7496c71975178ec1444c6856cce35834))

## [0.3.0](https://github.com/eiserv/Glint/compare/v0.2.0...v0.3.0) (2026-12-29)


### Features

* keep the effects in games that are played with the pointer ([e4e6549](https://github.com/eiserv/Glint/commit/e4e6549fd307b9b19f60515ba5c012513330930c))

## [0.2.0](https://github.com/eiserv/Glint/compare/v0.1.0...v0.2.0) (2026-12-29)


### Features

* add a keep awake mode with safe clicks ([46ecbf6](https://github.com/eiserv/Glint/commit/46ecbf64ea71d5cad0a62aa3cd158efe22a59139))
* add blur styles, gradients, sparks, click styles and a pointer finder ([c92aecb](https://github.com/eiserv/Glint/commit/c92aecb7eb9fe62674f9971f8ed4ec3d45a1af2b))
* add nine cursor designs in themed collections ([ab0c7ae](https://github.com/eiserv/Glint/commit/ab0c7aef348cff508d6102e69c2bc87823852244))
* **designs:** add nine cursor designs in three collections ([0854b50](https://github.com/eiserv/Glint/commit/0854b5065dadd22b63ef74350a5b1a4f9c8f1766))
* **effects:** add sparks, click styles and a shortcut that finds the pointer ([1297e71](https://github.com/eiserv/Glint/commit/1297e7134024f4dee894df3fcf477f68d729de4a))
* **engine:** add a keep awake mode ([e498d42](https://github.com/eiserv/Glint/commit/e498d42b93052a21f2419681ea57b52a9db6c57d))
* **motion:** add the styles Ink and Mist and color gradients ([00e793a](https://github.com/eiserv/Glint/commit/00e793a7ea933e6d6102001278665972f3737081))


### Performance Improvements

* **engine:** do not poll the pointer when Glint itself runs elevated ([4d39f18](https://github.com/eiserv/Glint/commit/4d39f18605fe1e015e46f7583a28f645c27862e0))
* **engine:** stop mouse reports while drawing and sleep without timers ([3dad9e5](https://github.com/eiserv/Glint/commit/3dad9e53eadc876dcc798a50d8136e432990999b))
* make the engine lighter in motion and silent at rest ([5880fb2](https://github.com/eiserv/Glint/commit/5880fb241b15d653a0e912c5cced858dfb7f3b71))
* **motion:** draw the same trail with half the copies ([81ffd09](https://github.com/eiserv/Glint/commit/81ffd099da35a481f9f280a0e8a2775b9d9e2464))
* **overlay:** touch only the pixels of the current frame ([e92ea9e](https://github.com/eiserv/Glint/commit/e92ea9ef1762c6b4a8011402d0c711f89fb76d2e))

## 0.1.0 (2026-12-29)


### Features

* **core:** add configuration, cursor formats, designs and motion model ([dadaeb3](https://github.com/eiserv/Glint/commit/dadaeb3f8bb9fa75cbc0ecd159c02be560542c85))
* **engine:** draw effects behind the native pointer and the text caret ([2a2d204](https://github.com/eiserv/Glint/commit/2a2d2045fb49d1b62c6a6c5297b4568316656fbc))
* **platform:** apply, read and restore Windows cursors ([e8893b0](https://github.com/eiserv/Glint/commit/e8893b0dfd8ccd34628901cb895bfa10a5412dc5))
* **render:** add Direct3D renderer with five blur styles and the caret smear ([0cdf639](https://github.com/eiserv/Glint/commit/0cdf63921f09c67c969df75f7ea6a91d03fd098e))
* **settings:** add native settings window with live preview ([5fabda4](https://github.com/eiserv/Glint/commit/5fabda46d4a244316358106159e66d1b5d40d348))
* **setup:** add per-user installer, uninstaller and build script ([063bb6a](https://github.com/eiserv/Glint/commit/063bb6ae048b9990a65a37de20ac85e79faa5e50))
* **update:** install new releases from GitHub automatically ([8a82b20](https://github.com/eiserv/Glint/commit/8a82b208647495e0ea7a921be06ed51e91cd71d3))


### Bug Fixes

* **ci:** pass lint options to clippy ([01d7af2](https://github.com/eiserv/Glint/commit/01d7af2802fb5ed66699b909e18d998dd49e16ea))
